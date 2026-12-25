// The wallpaper that's up, what comes next, and the ones that were up lately.
import { For, Show, onMount } from 'solid-js'
import { SettingRow } from '../components/SettingRow'
import { setting } from '../list'
import { Thumb, ago, wall } from '../parts/pictures'
import { get } from '../store'
import { chooseWallpaper, nextWallpaper, readWallpaper, shown } from '../wallnow'
import { Scene } from './scene'

export const WallpaperHead = () => (
  <>
    <Show when={get('wallpaper.win_w')}><span class="caps"><kbd>Win</kbd><kbd>W</kbd></span></Show>
    <button class="btn" onClick={chooseWallpaper}>Open the picker</button>
  </>
)

export function WallpaperHero() {
  onMount(readWallpaper)
  const now = () => shown()[0]
  const go = async (what: () => Promise<unknown>) => {
    if ((await what()) === null) return
    setTimeout(readWallpaper, 900)
  }
  return (
    <>
      <div class="wall-hero">
        <Scene />
        <div class="box side">
          <div class="now">
            <h2>{now()?.name ?? 'Your wallpaper'}</h2>
            <p>{now()?.at ? `Put up ${ago(now()!.at)}` : 'What’s up now shows here while Project Night Sky runs.'}</p>
            <div class="bar"><button class="btn" onClick={() => go(nextWallpaper)}>Next one</button><Show when={shown().length > 1}><button class="btn quiet" onClick={() => go(() => wall({ do: 'back' }))}>The one before</button></Show></div>
          </div>
          <SettingRow s={setting('wallpaper.kept')!} />
          <SettingRow s={setting('launch.wallpaper_seconds')!} />
        </div>
      </div>
      <Show when={shown().length > 1}>
        <section>
          <h2>Lately</h2>
          <div class="lately">
            <For each={shown().slice(1, 7)}>{(h) => <button class="tile" title={h.name} aria-label={`Put ${h.name} back up`} onClick={() => go(() => wall({ do: 'go', key: h.key }, 'Back up'))}><Thumb path={h.picture} class="wide" /></button>}</For>
          </div>
        </section>
      </Show>
    </>
  )
}
