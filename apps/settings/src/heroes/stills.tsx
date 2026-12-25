// The still picture at the top of the Desktop pages, as things are set now.
import { For, Show, onCleanup, onMount } from 'solid-js'
import { get } from '../store'
import { picture, readWallpaper } from '../wallnow'
import { Shot } from '../widgets/Shot'
import { editWidgets, follow, here, list } from '../widgets/live'
import { MiniDock, MiniIsland, MiniStart, MiniWidgets, MiniWindow, Scene } from './scene'

const seen = () => onMount(() => { if (!picture()) void readWallpaper() })
const along = (at: string | undefined) => ({ left: 'flex-start', centre: 'center', right: 'flex-end' })[at ?? ''] ?? 'center'

export function DockHero() {
  seen()
  return <Scene class={get('island.dock') ? '' : 'dimmed'}><div class="stand bottom"><MiniDock /></div></Scene>
}
export function IslandHero() {
  seen()
  return <Scene class={get('island.enabled') ? '' : 'dimmed'}><div class="stand top" style={{ 'justify-content': along(get('island.at')), 'padding-top': `${10 + Math.min(40, get('island.offset_y') ?? 0)}px` }}><MiniIsland scale={1.35} /></div></Scene>
}
export function StartHero() {
  seen()
  return <Scene><div class="stand bottom" style={{ 'justify-content': along(get('start.at') === 'part' ? 'centre' : get('start.at')) }}><MiniStart /></div></Scene>
}
export function WidgetsHero() {
  seen()
  onCleanup(follow())
  const drawn = () => JSON.stringify(here()!.widgets.map((w) => [w.kind, w.rect, w.own]))
  return (
    <Show when={get('desk.on') && list()?.on && here()} fallback={<Scene class={get('desk.on') ? '' : 'dimmed'}><div class="stand middle"><MiniWidgets /></div></Scene>}>
      <button class="wg-hero" aria-label="Your desktop. Edit it" onClick={() => void editWidgets()}><Shot of={{ of: 'now' }} shape={here()!.size[0] / here()!.size[1]} depends={drawn()} /></button>
    </Show>
  )
}
export function WindowsHero() {
  seen()
  return (
    <Scene>
      <div class="stand middle cards-row"><For each={[1, 2, 3]}>{(n) => <MiniWindow class={n === 2 ? 'front' : ''} lines={n === 2 ? [70, 92, 84, 46] : [60, 80]} />}</For></div>
      <Show when={get('builtin.snapping')}><i class="snap-line" /></Show>
    </Scene>
  )
}
