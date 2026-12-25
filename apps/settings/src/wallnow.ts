// The wallpaper that's up now: its name, its small picture, and the ones before it.
import { createSignal } from 'solid-js'
import { api } from './api'
import { say } from './components/ui'
import { small } from './parts/pictures'

export type Shown = { key: string; name: string; at?: number; set?: string; picture?: string | null }
// The one that's up, then the ones before it.
const [shown, setShown] = createSignal<Shown[]>([])
export { shown }
/** The small picture as something to draw; nothing until there is one. */
export const [picture, setPicture] = createSignal('')

export async function readWallpaper() {
  const h = await api.wallpaper({ do: 'history' }).catch(() => null)
  // Going back moves the mark, not the list.
  const list = ((h?.list ?? []) as Shown[]).slice(h?.cursor ?? 0)
  setShown(list)
  const now = list[0]?.picture
  setPicture(now ? await small(now) : '')
}

const ask = (to: 'next' | 'pick') => api.wallpaperGo(to).then(() => true).catch((e) => { say(String(e), true); return null })
export const nextWallpaper = () => ask('next')
/** The picker, on the desktop itself. */
export const chooseWallpaper = () => ask('pick')
