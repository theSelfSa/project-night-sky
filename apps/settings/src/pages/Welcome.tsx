// The first steps: a look, a wallpaper, which pieces you want, and the keys
// that open things. Each step saves as you click, and all of it can wait.
import { For, Match, Show, Switch, createResource, createSignal } from 'solid-js'
import { api } from '../api'
import { Mark } from '../components/Mark'
import { SettingRow } from '../components/SettingRow'
import { Sheet } from '../components/Sheet'
import { Caps } from '../components/fields'
import { Toggle, say } from '../components/ui'
import { pressed, setPressed } from '../hands'
import { setting } from '../list'
import { wear } from '../own'
import { mappingName } from '../model'
import { MiniDesk } from '../heroes/scene'
import { Thumb } from '../parts/pictures'
import { change, get, hasDial, model, save, takeModel, waiting } from '../store'
import { chooseWallpaper, nextWallpaper, readWallpaper, shown } from '../wallnow'
import { setWelcoming } from '../welcome'

const STEPS = ['Pick a look', 'Pick a wallpaper', 'Which pieces do you want?', 'How things open'] as const

const PIECES: [string, string, string][] = [
  ['island.dock', 'Dock', "Your apps, sound, Wi-Fi and the clock, in place of Windows' taskbar. Switch it off and the taskbar comes back."],
  ['island.enabled', 'Island', 'A small pill at the top: music, calls, timers and what you just changed.'],
  ['desk.on', 'Widgets', 'Clocks, weather, music and more, on your wallpaper.'],
  ['start.win_key', "Project Night Sky's Start", 'The Windows key opens a search for apps, files and settings.'],
  ['controls.hold_menu', 'Right-click menu', "What you can do with a file, round the pointer. Hold Shift for the one Windows has."],
  ['island.switcher', 'Alt+Tab', 'Your windows as pictures, in place of the one Windows has.'],
  ['island.weather', 'Weather', 'In Start and at the top of the screen. It asks wttr.in, which sees your internet address. Off, only a weather widget you add asks it.'],
]

export default function Welcome() {
  const [at, setAt] = createSignal(0)
  const [list] = createResource(() => api.themeList().then((l) => l?.themes.filter((t) => !t.broken) ?? []).catch(() => []))
  void readWallpaper()
  const close = () => setWelcoming(false)
  const middleButton = async () => {
    try {
      takeModel(await api.setMapping('', [['mouse3', 'side_left_lower']], `Middle button: ${mappingName('side_left_lower')}`))
      if (!get('controls.mouse')) await change('controls.mouse', true)
      say('Hold the middle button to open the wheel')
    } catch (e) {
      say(String(e), true)
    }
  }
  const step = (n: number) => {
    setPressed(false)
    setAt(n)
  }
  const last = () => at() === STEPS.length - 1
  return (
    <Sheet label="Welcome to Project Night Sky" class="welcome" onClose={close}>
      <header>
        <div class="steps-at" aria-hidden="true"><For each={STEPS}>{(_, i) => <i classList={{ on: i() <= at() }} />}</For></div>
        <div class="t" role="status">{STEPS[at()]}</div>
        <div class="s">{at() === 0 ? 'Welcome to Project Night Sky. One theme dresses the dock, Start, widgets and this window.' : at() === 1 ? 'Pick one now, or bring your own pictures.' : at() === 2 ? 'Turn on what you like. Everything has its own page here later.' : 'Try one now. You can change every key later.'}</div>
      </header>
      <div class="inside">
        <Switch>
          <Match when={at() === 0}>
            <div class="cards small">
              <For each={list()} fallback={<p>{list.loading ? 'Looking…' : 'The themes will be on the Themes page.'}</p>}>
                {(t) => {
                  const on = () => (model().appearance?.theme || 'graphite') === t.id
                  return (
                    <button class="card" classList={{ on: on() }} aria-pressed={on()} onClick={() => !on() && wear('all', t)}>
                      <span class="shot"><MiniDesk values={t.values} /><Show when={on()}><span class="ticked"><Mark name="tick" size={14} weight={2.6} /></span></Show></span>
                      <span class="called">{t.name}</span>
                    </button>
                  )
                }}
              </For>
            </div>
          </Match>
          <Match when={at() === 1}>
            <div class="box">
              <div class="set">
                <Thumb path={shown()[0]?.picture} />
                <div class="says"><div class="name">{shown()[0]?.name ?? 'The one you have'}</div><div class="help">On your desktop now</div></div>
                <button class="btn" onClick={() => void nextWallpaper().then(() => setTimeout(readWallpaper, 900))}>Another one</button>
                <button class="btn primary" onClick={chooseWallpaper}>Choose on the desktop</button>
              </div>
              <SettingRow s={setting('wallpaper_sources.folders')!} />
              <SettingRow s={setting('launch.wallpaper_seconds')!} />
            </div>
          </Match>
          <Match when={at() === 2}>
            <div class="box">
              <For each={PIECES}>
                {([id, name, about]) => {
                  // One that another piece holds up says so, and isn't shown as on.
                  const held = () => { const s = setting(id); return s ? waiting(s) : null }
                  return (
                    <div class="set"><div class="says"><div class="name">{name}</div><div class="help">{held()?.why ?? about}</div></div><Toggle label={name} on={!!get(id) && !held()} busy={!!held()} onChange={(v) => void change(id, v)} /></div>
                  )
                }}
              </For>
            </div>
          </Match>
          <Match when={at() === 3}>
            <div class="box">
              <div class="set">
                <div class="says"><div class="name">Open the wheel</div><div class="help">Then the arrows, and Enter to pick. Esc closes it.</div></div>
                <Caps keys="ctrl+alt+shift+space" />
              </div>
              <div class="set">
                <div class="says"><div class="name">Or hold the side button on your mouse</div><div class="help">Flick toward what you want and let go. A quick click still does what it always did.</div></div>
                <button class="btn quiet" onClick={middleButton}>I have no side buttons</button>
                <Toggle label="Mouse buttons" on={!!get('controls.mouse')} onChange={(v) => void change('controls.mouse', v)} />
              </div>
              <Show when={get('start.win_key') && get('island.enabled')}><div class="set"><div class="says"><div class="name">Find anything</div><div class="help">Type an app, a file, a setting or a sum.</div></div><Caps keys="win" /></div></Show>
              <Show when={get('wallpaper.win_w')}><div class="set"><div class="says"><div class="name">Next wallpaper</div><div class="help">Hold it to look through all of them.</div></div><Caps keys="win+w" /></div></Show>
              <Show
                when={hasDial()}
                fallback={<div class="set"><div class="says"><div class="name">A Ulanzi dial</div><div class="help">Pair it in Windows' Bluetooth settings and it gets a page of its own here.</div></div><button class="btn quiet" onClick={() => { void save([[['controls', 'dial'], true]], 'Dial'); void api.open('ms-settings:bluetooth') }}>I have one</button></div>}
              >
                <div class="set"><div class="says"><div class="name">Your dial</div><div class="help">Press any key on it. Close Ulanzi Studio if nothing happens.</div></div></div>
              </Show>
            </div>
            <p role="status"><Show when={pressed()} fallback="Try one: this window notices."><span class="done"><Mark name="tick" size={16} weight={2.4} />That worked, and it works in every app.</span></Show></p>
          </Match>
        </Switch>
      </div>
      <footer>
        <Show when={at() > 0} fallback={<button class="btn quiet" onClick={close}>Not now</button>}><button class="btn quiet" onClick={() => step(at() - 1)}>Back</button></Show>
        <span class="gap" />
        <button class="btn primary" data-first onClick={() => (last() ? close() : step(at() + 1))}>{last() ? 'Done' : 'Next'}</button>
      </footer>
    </Sheet>
  )
}
