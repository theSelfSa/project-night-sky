// The widget editor's side panel: a window of its own beside the desktop it
// changes. It stands on the side the chosen widget isn't, goes out of the way
// while something is dragged, and leaves with the editor.
import { For, Match, Show, Switch, createEffect, createSignal, on, onCleanup, onMount } from 'solid-js'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { api, onNightSky } from '../api'
import { Asks } from '../components/Sheet'
import { Toast, say } from '../components/ui'
import { largeText, setMotion } from '../prefs'
import { applyTheme } from '../theme'
import { Desktops, Gallery } from './Gallery'
import { Options, PARTS, State, bagOf, partsOf } from './options'
import { act, actSaid, askDesk, chosen, follow, gone, here, hold, kindOf, kinds, list, type Kind, type Screen } from './live'

/** The panel, in the design's units: its width, and its distance from the edges. */
const WIDE = 404
const EDGE = 14
/** Hidden this long, it's let go: nothing stays for a window nobody sees. */
const LEAVE = 60_000

const ICONS: Record<string, string> = {
  undo: 'M8 5 4 9l4 4M4 9h10a6 6 0 0 1 0 12h-3',
  redo: 'm16 5 4 4-4 4M20 9H10a6 6 0 0 0 0 12h3',
  copy: 'M8 8h12v12H8zM16 8V4H4v12h4',
  lock: 'M5 11h14v9H5zM8 11V8a4 4 0 0 1 8 0v3',
  open: 'M5 11h14v9H5zM8 11V8a4 4 0 0 1 7.5-2',
  bin: 'M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5',
}
const Glyph = (props: { name: string }) => <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d={ICONS[props.name]} /></svg>
const Tool = (props: { icon: string; label: string; keys?: string; on?: boolean; disabled?: boolean; onClick: () => void }) => (
  <button class="wg-tool" classList={{ on: props.on }} aria-pressed={props.on} aria-label={props.label} title={props.keys ? `${props.label} (${props.keys})` : props.label} disabled={props.disabled} onClick={props.onClick}><Glyph name={props.icon} /></button>
)

type View = 'style' | 'add' | 'desktops'
const [view, setView] = createSignal<View>('style')
const [part, setPart] = createSignal('look')
const [forAll, setForAll] = createSignal(false)

/** Large text takes more room. */
const wideNow = () => WIDE * (largeText() ? 1.2 : 1)

/** Where it stands on a screen, in pixels; on the left when that keeps it off the widget. */
function placeOn(s: Screen, left: boolean, small: boolean): [number, number, number, number] {
  const k = s.rect[2] / s.size[0]
  const wide = Math.round(wideNow() * k)
  const edge = Math.round(EDGE * k)
  const high = small ? Math.round(64 * k) : s.rect[3] - edge * 2
  return [left ? s.rect[0] + edge : s.rect[0] + s.rect[2] - edge - wide, s.rect[1] + edge, wide, high]
}

export default function Panel() {
  onCleanup(follow())
  const one = () => (forAll() ? undefined : chosen())
  const kind = () => kindOf(one()?.kind ?? '')
  const bag = bagOf(one, () => (here() ? [here()!] : []))
  const parts = () => partsOf(kind(), !one())
  const shownPart = () => (parts().includes(part()) ? part() : 'look')
  const undo = (what: 'undo' | 'redo') => void act({ do: what }, here()?.screen)
  const quit = () => void askDesk({ do: 'close' }).catch(() => {})
  const remove = () => {
    const o = chosen()
    if (o) void actSaid({ do: 'remove', id: o.id }, `${kindOf(o.kind)?.title ?? 'Widget'} removed`, here()?.screen)
  }

  // Project Night Sky's own colours, read once and whenever the look changes.
  const dress = () => api.model().then((m) => { applyTheme(m.appearance?.values ?? {}); setMotion(m.motion, m.appearance?.values?.motion) }).catch(() => {})
  let look = ''
  onMount(() => {
    void dress()
    const heard = onNightSky((m) => {
      if (m.type !== 'status') return
      const now = JSON.stringify([m.look?.dark, m.look?.wallpaper, m.look?.plain])
      if (look && look !== now) void dress()
      look = now
    })
    onCleanup(() => void heard.then((off) => off()))
  })

  // ---- where it stands

  let left = false
  const covers = (s: Screen, onLeft: boolean) => {
    const w = list()?.chosen && chosen()
    if (!w) return 0
    const x = onLeft ? EDGE : s.size[0] - EDGE - wideNow()
    return Math.max(0, Math.min(x + wideNow(), w.rect[0] + w.rect[2]) - Math.max(x, w.rect[0]))
  }
  let leaving: number | undefined
  let was = ''
  createEffect(() => {
    const l = list()
    const s = here()
    const shown = !!l?.editing && !!s && !gone() && !s.held && !dragging()
    clearTimeout(leaving)
    if (l && (!l.editing || gone())) leaving = window.setTimeout(() => void getCurrentWindow().close(), LEAVE)
    if (!s) {
      if (l || gone()) void api.widgetsPlace([0, 0, 0, 0], false).catch(() => {})
      return
    }
    // Where it is, unless it's in the way there and wouldn't be on the other side.
    if (covers(s, left) > covers(s, !left)) left = !left
    const at = placeOn(s, left, !!l?.trying)
    const now = JSON.stringify([at, shown])
    if (now === was) return
    was = now
    void api.widgetsPlace(at, shown).catch(() => {})
  })
  // Adding one chooses it, but one may want to add another.
  let adding = 0
  // A widget chosen on the desktop is what one came to change.
  createEffect(on(() => list()?.chosen?.id, (id) => {
    if (id === undefined || adding || dragging()) return
    setForAll(false)
    setView('style')
  }, { defer: true }))
  // Opened again, it begins where one begins.
  createEffect(on(() => list()?.editing, (editing) => { if (editing) { setView(list()?.screens.some((s) => s.widgets.length) ? 'style' : 'add'); setForAll(!list()?.chosen) } }))

  // ---- a widget dragged out of the gallery onto the desktop

  const [dragging, setDragging] = createSignal(false)
  /** The pointer in a screen's units, wherever this window is. */
  const onScreen = (e: PointerEvent, corner: { x: number; y: number }) => {
    const [x, y] = [corner.x + (e.screenX - window.screenX) * devicePixelRatio, corner.y + (e.screenY - window.screenY) * devicePixelRatio]
    const s = list()?.screens.find((s) => x >= s.rect[0] && x < s.rect[0] + s.rect[2] && y >= s.rect[1] && y < s.rect[1] + s.rect[3])
    if (!s) return null
    const k = s.rect[2] / s.size[0]
    return { s, x: (x - s.rect[0]) / k, y: (y - s.rect[1]) / k }
  }
  const drag = (k: Kind, e: PointerEvent) => {
    const tile = e.target as HTMLElement
    let corner: { x: number; y: number } | null = null
    let made: Promise<{ id: number; screen: string } | null> | null = null
    let last: ReturnType<typeof onScreen> = null
    void getCurrentWindow().outerPosition().then((p) => { corner = p })
    tile.setPointerCapture(e.pointerId)
    const inside = (e: PointerEvent) => e.clientX >= 0 && e.clientY >= 0 && e.clientX < innerWidth && e.clientY < innerHeight
    const put = async (final: boolean) => {
      const w = await made
      const at = last
      if (!w || !at || at.s.screen !== w.screen) return
      const size = list()?.screens.find((s) => s.screen === w.screen)?.widgets.find((x) => x.id === w.id)?.rect
      const to = { do: 'at', id: w.id, x: at.x - (size?.[2] ?? 0) / 2, y: at.y - (size?.[3] ?? 0) / 2 }
      if (final) void act(to, w.screen)
      else hold(to, w.screen)
    }
    const move = (e: PointerEvent) => {
      if (!corner) return
      const at = onScreen(e, corner)
      if (at) last = at
      if (!made && !inside(e) && at) {
        setDragging(true)
        made = act({ do: 'add', kind: k.id, at: [at.x, at.y] }, at.s.screen).then((d) => (d.ok && d.choose ? { id: d.choose, screen: at.s.screen } : null))
      }
      if (made) void put(false)
    }
    const end = () => {
      tile.removeEventListener('pointermove', move)
      tile.removeEventListener('pointerup', end)
      tile.removeEventListener('pointercancel', end)
      void (made ? put(true) : Promise.resolve()).then(() => setDragging(false))
    }
    tile.addEventListener('pointermove', move)
    tile.addEventListener('pointerup', end)
    tile.addEventListener('pointercancel', end)
    return true
  }

  // ---- keys: the same as on the desktop, wherever they mean nothing else

  const keys = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return
    const box = (e.target as HTMLElement).closest?.('input:not([type="range"]), textarea, select')
    const key = e.key.toLowerCase()
    if (e.key === 'Escape') {
      e.preventDefault()
      if (list()?.dip) void askDesk({ do: 'dip', key: '' })
      else if (list()?.trying) void askDesk({ do: 'try', on: false })
      else if (box) (e.target as HTMLElement).blur()
      else if (view() !== 'style') setView('style')
      else if (chosen()) void askDesk({ do: 'choose', id: null })
      else quit()
    } else if (box) return
    else if (e.ctrlKey && key === 'z') { e.preventDefault(); undo(e.shiftKey ? 'redo' : 'undo') }
    else if (e.ctrlKey && key === 'y') { e.preventDefault(); undo('redo') }
    else if (e.ctrlKey && key === 'd' && chosen()) { e.preventDefault(); void act({ do: 'twin', id: chosen()!.id }, here()?.screen) }
    else if (e.key === 'Delete') { e.preventDefault(); remove() }
  }
  const noMenu = (e: MouseEvent) => { if (!(e.target as HTMLElement).closest?.('input, textarea')) e.preventDefault() }
  onMount(() => {
    window.addEventListener('keydown', keys)
    document.addEventListener('contextmenu', noMenu)
    onCleanup(() => { window.removeEventListener('keydown', keys); document.removeEventListener('contextmenu', noMenu) })
  })

  const copyStyle = async () => { const d = await act({ do: 'copy', id: one()!.id }, here()!.screen); if (d.ok) say('Style copied. Choose another widget, then Paste style.') }
  return (
    <div class="wg-panel">
      <Show when={list() && kinds() && here()} fallback={<div class="wg-wait">{gone() ? "Project Night Sky isn't running" : ''}</div>}>
        <Show when={!list()!.trying} fallback={<div class="wg-trying"><span>Trying it out</span><button class="btn primary" onClick={() => void askDesk({ do: 'try', on: false })}>Back to editing</button></div>}>
          <header class="wg-head">
            <Tool icon="undo" label="Undo" keys="Ctrl+Z" disabled={!here()!.undo} onClick={() => undo('undo')} />
            <Tool icon="redo" label="Redo" keys="Ctrl+Y" disabled={!here()!.redo} onClick={() => undo('redo')} />
            <span class="gap" />
            <button class="btn" disabled={!here()!.widgets.length} onClick={() => void askDesk({ do: 'try', on: true })}>Try it</button>
            <button class="btn primary" onClick={quit}>Done</button>
          </header>
          <nav class="seg wg-side wg-views">
            <For each={[['style', 'Style'], ['add', 'Add widgets'], ['desktops', 'Desktops']] as [View, string][]}>{([v, words]) => <button class={view() === v ? 'on' : ''} aria-pressed={view() === v} onClick={() => setView(v)}>{words}</button>}</For>
          </nav>
          <Switch>
            <Match when={view() === 'add'}><div class="wg-body"><Gallery onDrag={drag} onAdding={(on) => { adding += on ? 1 : -1 }} /></div></Match>
            <Match when={view() === 'desktops'}><div class="wg-body"><Desktops /></div></Match>
            <Match when={view() === 'style'}>
              <div class="wg-top">
                <Show when={one()} fallback={<div class="wg-name"><h2>All widgets</h2><Show when={chosen()}><button class="btn small" onClick={() => setForAll(false)}>Only the {kindOf(chosen()!.kind)?.title.toLowerCase()}</button></Show></div>}>
                  {(o) => (
                    <div class="wg-name">
                      <h2 class="cut">{kind()?.title}</h2>
                      <Tool icon="copy" label="Duplicate" keys="Ctrl+D" disabled={here()!.full} onClick={() => void act({ do: 'twin', id: o().id }, here()!.screen)} />
                      <Tool icon={o().locked ? 'lock' : 'open'} label={o().locked ? 'Unlock' : 'Lock in place'} on={o().locked} onClick={() => void act({ do: 'lock', id: o().id, on: !o().locked }, here()!.screen)} />
                      <Tool icon="bin" label="Remove" keys="Delete" onClick={remove} />
                      <button class="btn small" onClick={() => setForAll(true)}>All widgets</button>
                    </div>
                  )}
                </Show>
                <div class="wg-tabs" role="group" aria-label="Parts of the style">
                  <For each={parts()}>{(p) => <button aria-pressed={shownPart() === p} classList={{ on: shownPart() === p }} onClick={() => setPart(p)}>{PARTS[p]}</button>}</For>
                </div>
              </div>
              <div class="wg-body">
                <Options one={one()} bag={bag} screen={here()!} part={shownPart()} />
              </div>
              <footer class="wg-foot">
                <State all={!one()} />
                <div class="wg-more">
                  <Show when={one()} fallback={<button class="btn small quiet" disabled={!Object.keys(here()!.shared).length} onClick={() => void actSaid({ do: 'reset', id: null, key: null }, 'Every style is automatic again', here()!.screen)}>Reset all styles</button>}>
                    {(o) => (
                      <>
                        <button class="btn small quiet" onClick={() => void copyStyle()}>Copy style</button>
                        <Show when={here()!.style}><button class="btn small quiet" onClick={() => void act({ do: 'paste', id: o().id }, here()!.screen)}>Paste style</button></Show>
                        <Show when={!kind()?.panel && Object.keys(o().own).length}><button class="btn small quiet" onClick={() => void actSaid({ do: 'share', id: o().id }, 'Every widget now has this style', here()!.screen)}>Use for all</button></Show>
                        <Show when={Object.keys(o().own).length}><button class="btn small quiet" onClick={() => void actSaid({ do: 'reset', id: o().id, key: null }, 'The widget is automatic again', here()!.screen)}>Reset</button></Show>
                      </>
                    )}
                  </Show>
                </div>
              </footer>
            </Match>
          </Switch>
        </Show>
      </Show>
      <Toast />
      <Asks />
    </div>
  )
}
