// Project Night Sky's own window: a rail of pages, a search that finds any setting, and
// one page at a time. While it's in front, the dial moves through it instead of acting.
import { ErrorBoundary, For, Match, Show, Switch, createEffect, createMemo, createSignal, lazy, on, onCleanup, onMount, type Component } from 'solid-js'
import { Dynamic } from 'solid-js/web'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { api, mayLeave, onNightSky, onPage, type Model } from './api'
import LookBar from './components/LookBar'
import { Mark } from './components/Mark'
import { Asks, ask } from './components/Sheet'
import { Toast, undoNow } from './components/ui'
import * as nav from './dialnav'
import { go, goBack, goUp, place, query, ready, setQuery } from './go'
import { setFlash, setPressed, setSelected } from './hands'
import { PAGES, pageOf, type Page } from './list'
import { trial } from './look'
import { calm, remember, remembered, setMotion } from './prefs'
import { startNightSky } from './problems'
import { hasDial, lastStatus, loaded, offline, refreshStatus, setDialMet, setOffline, status, takeModel, takeStatus, takeUsual } from './store'
import { applyTheme } from './theme'
import { setWelcoming, welcoming } from './welcome'
import SettingsPage from './components/SettingsPage'
import Home from './pages/Home'

const Search = lazy(() => import('./pages/Search'))
const Welcome = lazy(() => import('./pages/Welcome'))
const OneApp = lazy(() => import('./parts/one-app'))
const OneMod = lazy(() => import('./parts/mods').then((m) => ({ default: m.OneMod })))

const WELCOMED = 'nightsky.welcomed'
const CONTROLS = ['top_left', 'top_middle', 'top_right', 'side_left_upper', 'side_left_lower', 'side_right_upper', 'side_right_lower', 'knob_turn', 'knob_press_turn', 'knob_click']

/** The rail: pages by their group, in the list's order. */
const RAIL = PAGES.filter((p) => !p.id.includes('/')).reduce<{ name?: string; pages: Page[] }[]>((groups, p) => {
  const last = groups[groups.length - 1]
  if (last && last.name === p.group) last.pages.push(p)
  else groups.push({ name: p.group, pages: [p] })
  return groups
}, [])

export default function App() {
  const [error, setError] = createSignal('')
  // Nothing is drawn before it's known which page was asked for.
  const [started, setStarted] = createSignal(false)
  let search: HTMLInputElement | undefined

  let stamp = 0
  const load = async () => {
    try {
      const [now, m] = await Promise.all([api.configStamp(), api.model()])
      stamp = now
      takeModel(m)
      setError('')
    } catch (e) {
      takeModel(null)
      setError(String(e))
    }
  }
  /** Picks up edits made in Notepad or anywhere else while this window was away. */
  const reload = async () => {
    if ((await api.configStamp()) !== stamp) void load()
  }
  const recover = async (how: () => Promise<Model>) => {
    try {
      takeModel(await how())
      stamp = await api.configStamp()
      setError('')
    } catch (e) {
      setError(String(e))
    }
  }
  createEffect(on(() => place().page, () => requestAnimationFrame(() => document.querySelector('.rail .nav.on')?.scrollIntoView({ block: 'nearest' }))))
  createEffect(() => {
    const m = loaded()
    if (!m) return
    const values = trial()?.values ?? m.appearance?.values ?? {}
    applyTheme(values)
    setMotion(m.motion, values.motion)
  })
  // The time of day, the wallpaper or the plain look changed what this window is drawn in.
  createEffect(on(() => { const l = lastStatus()?.look; return l && `${l.dark} ${l.wallpaper} ${l.plain}` }, (now, was) => { if (was && now && now !== was) void load() }, { defer: true }))

  const keys = (e: KeyboardEvent) => {
    const box = (e.target as HTMLElement).closest?.('input, textarea')
    if (e.ctrlKey && e.key.toLowerCase() === 'f') {
      e.preventDefault()
      search?.focus()
      search?.select()
    } else if (e.ctrlKey && e.key.toLowerCase() === 'z' && !box && undoNow()) e.preventDefault()
    else if (e.altKey && e.key === 'ArrowLeft') {
      e.preventDefault()
      void goBack()
    }
  }
  const mouse = (e: MouseEvent) => {
    if (e.button !== 3) return
    e.preventDefault()
    void goBack()
  }
  /** The browser's own menu has no place here, except for cutting and pasting in a box. */
  const noMenu = (e: MouseEvent) => {
    if (!(e.target as HTMLElement).closest?.('input:not([type="color"]):not([type="file"]), textarea')) e.preventDefault()
  }

  // While this window is in front, the dial moves through it.
  const editMode = (on: boolean) => api.ipc({ op: 'edit_mode', on }).catch(() => {})
  onMount(async () => {
    const listening = onNightSky((m) => {
      if (m.type === 'status') {
        // A restarted Project Night Sky doesn't know this window is in front.
        const back = offline() && document.hasFocus()
        takeStatus(m)
        setOffline(false)
        if (back) void editMode(true)
      } else if (m.type === 'offline') setOffline(true)
      else if (m.type === 'hand') setPressed(true)
      else if (m.type === 'input' && m.pressed && CONTROLS.includes(m.control) && place().page !== 'dial/typing' && document.hasFocus()) {
        // Input arrives even with this window behind others, so it only counts
        // in front. The knob and top middle key move around; on the dial's
        // page any other key finds itself.
        setPressed(true)
        if (m.control === 'knob_turn') nav.turn(m.right)
        else if (m.control === 'knob_press_turn') nav.scroll(m.right)
        else if (m.control === 'knob_click') nav.click()
        else if (m.control === 'top_middle' && nav.back(!!query() || !!place().which || place().page.includes('/'), goUp)) return
        else if (place().page === 'dial') {
          setSelected(m.control)
          setFlash({ control: m.control, at: Date.now() })
        }
      }
    })
    const focus = () => {
      document.documentElement.classList.remove('behind')
      void editMode(true)
      void reload()
    }
    const blur = () => {
      // Nothing moves here while another window is in front.
      document.documentElement.classList.add('behind')
      void editMode(false)
    }
    window.addEventListener('keydown', keys)
    window.addEventListener('mouseup', mouse)
    document.addEventListener('contextmenu', noMenu)
    window.addEventListener('focus', focus)
    window.addEventListener('blur', blur)
    // Project Night Sky's Start opens a settings page: at launch, or with this window open.
    const paging = onPage((route) => void go(route))
    const unfollow = nav.follow()
    onCleanup(() => {
      void listening.then((off) => off())
      void paging.then((off) => off())
      unfollow()
      window.removeEventListener('keydown', keys)
      window.removeEventListener('mouseup', mouse)
      document.removeEventListener('contextmenu', noMenu)
      window.removeEventListener('focus', focus)
      window.removeEventListener('blur', blur)
      void editMode(false)
    })
    const usual = api.usualSettings().then((u) => takeUsual(u ?? {})).catch(() => {})
    const known = api.dialKnown().then((k) => setDialMet(!!k)).catch(() => {})
    const wanted = api.wantedPage().catch(() => null)
    const live = refreshStatus()
    await Promise.all([usual, load()])
    const route = await wanted
    await (route ? go(route) : ready('home'))
    setStarted(true)
    void getCurrentWindow().show()
    if (loaded() && !remembered(WELCOMED)) {
      remember(WELCOMED, 'yes')
      setWelcoming(true)
    }
    if (document.hasFocus()) focus()
    await Promise.all([known, live])
    if (offline() || !lastStatus()) void startNightSky()
  })

  const state = createMemo((): { text: string; warn?: boolean; dial?: boolean; start?: boolean } | null => {
    const s = status()
    if (!loaded()) return null
    if (!s) return { text: "Project Night Sky isn't running", warn: true, start: true }
    if (s.paused) return { text: 'Paused', warn: true }
    if (!hasDial()) return null
    return s.connected ? { text: s.battery != null ? `Dial ${s.battery}%` : 'Dial', dial: true } : { text: 'Dial asleep. Press a key on it', dial: true }
  })
  const closeWindow = async () => { if (await mayLeave()) void getCurrentWindow().close() }
  const here = () => place().page.split('/')[0]
  const view = createMemo(() => `${place().page}|${place().which ?? ''}`)

  const searchKeys = (e: KeyboardEvent) => {
    if (e.key === 'Escape') setQuery('')
    else if (e.key === 'Enter' || e.key === 'ArrowDown') {
      e.preventDefault()
      document.querySelector<HTMLElement>('main section button:not(:disabled), main section input:not(:disabled), main section select:not(:disabled)')?.focus()
    }
  }
  // One page that can't be drawn doesn't take the rest of the window with it.
  const broken = (e: unknown, again: () => void) => (
    <main class="page">
      <header class="head"><h1>This page didn't open</h1></header>
      <p class="lead">Your settings are as they were, and every other page still works.</p>
      <p class="notice can-copy">{String(e)}</p>
      <div class="bar"><button class="btn" onClick={again}>Try again</button></div>
    </main>
  )
  const Page = () => {
    const now = place()
    if (now.page === 'apps' && now.which) return <OneApp name={now.which} />
    if (now.page === 'mods' && now.which) return <OneMod id={now.which} />
    return now.page === 'home' ? <Home /> : <SettingsPage id={now.page} />
  }

  return (
    <div class="app">
      <header class="titlebar" data-tauri-drag-region>
        <span class="wordmark" data-tauri-drag-region>Project Night Sky</span>
        <label class="finder" classList={{ on: !!query() }}>
          <Mark name="search" size={16} />
          <input ref={search} type="text" spellcheck={false} placeholder="Find a setting" aria-label="Find a setting" value={query()} onInput={(e) => setQuery(e.currentTarget.value)} onKeyDown={searchKeys} />
          <Show when={query()} fallback={<kbd aria-hidden="true">Ctrl F</kbd>}><button aria-label="Clear" onClick={() => { setQuery(''); search?.focus() }}><Mark name="x" size={14} /></button></Show>
        </label>
        <span class="drag" data-tauri-drag-region />
        <Show when={state()}>
          {(s) => (
            <span class="status" classList={{ warn: s().warn }} role="status">
              <Show when={s().dial} fallback={<i class="dot-mark" />}><Mark name="dial" size={16} /></Show>
              {s().text}
              <Show when={s().start}><button class="btn small" onClick={startNightSky}>Start it</button></Show>
            </span>
          )}
        </Show>
        <button class="winbtn" aria-label="Minimise" onClick={() => getCurrentWindow().minimize()}><Mark name="min" size={16} /></button>
        <button class="winbtn close" aria-label="Close" onClick={closeWindow}><Mark name="x" size={16} /></button>
      </header>
      <Show when={loaded()?.error}><p class="problem">Your settings file has a mistake in it, so Project Night Sky keeps using the last copy that worked: <span class="can-copy">{loaded()!.error}</span> <button class="link" onClick={() => api.open('settings')}>Open it</button></p></Show>
      <div class="body">
        <nav class="rail" aria-label="Pages">
          <For each={RAIL}>
            {(g) => (
              <div class="group">
                <Show when={g.name}><h2>{g.name}</h2></Show>
                <For each={g.pages.filter((p) => !p.dial || hasDial())}>
                  {(p) => <button class="nav" classList={{ on: here() === p.id && !query() }} aria-current={place().page === p.id && !query() ? 'page' : undefined} onClick={() => go({ page: p.id })}><Mark name={p.icon ?? 'app'} size={17} />{p.label}</button>}
                </For>
              </div>
            )}
          </For>
        </nav>
        <Show
          when={started() && loaded()}
          fallback={
            <main class="page">
              <Show when={error()}>
                <header class="head"><h1>Your settings file has a problem</h1></header>
                <p class="lead">Nothing has been changed. Project Night Sky keeps using the last copy that worked until this is fixed.</p>
                <p class="notice can-copy">{error()}</p>
                <div class="bar">
                  <button class="btn primary" onClick={() => recover(api.restoreSettings)}>Bring back the last good copy</button>
                  <button class="btn" onClick={() => api.open('settings')}>Open the file</button>
                  <button class="btn quiet" onClick={async () => { if (await ask({ title: 'Put everything back to how it came?', body: 'A copy of your file is kept.', yes: 'Start over', no: 'Not now' })) void recover(api.resetAll) }}>Start over</button>
                </div>
              </Show>
            </main>
          }
        >
          <Switch>
            <Match when={query().trim()}><ErrorBoundary fallback={broken}><Search /></ErrorBoundary></Match>
            <Match when={view()} keyed><ErrorBoundary fallback={broken}><Page /></ErrorBoundary></Match>
          </Switch>
        </Show>
      </div>
      <Show when={welcoming() && loaded()}><Welcome /></Show>
      <LookBar onModel={takeModel} />
      <Toast />
      <Asks />
    </div>
  )
}
