// The right-click menu as this window shows it: its styles, pictures of them
// drawn by the menu itself, and the real one to try.
import { createEffect, createSignal, onCleanup } from 'solid-js'
import { api, type LookPatch } from './api'
import { lookOf, saveLook } from './look'
import { say } from './components/ui'
import { MENU_FORMS } from './model'
import { nameOfTheme, themeOf, valuesOf } from './own'
import { model, takeModel } from './store'

const look = () => lookOf(model())
export const styleCalled = (id: string) => MENU_FORMS.find((f) => f.id === id)?.name ?? MENU_FORMS[0].name
/** The theme the menu is drawn in, by name: yours, or its own. */
export const menuTheme = () => nameOfTheme(themeOf('menu'))
/** The style that theme comes with. */
export const themesStyle = () => valuesOf('menu')['menu-form'] || MENU_FORMS[0].id
/** The one you chose, whatever the theme; nothing while it's the theme's. */
export const ownStyle = () => look().menu ?? ''
export const styleNow = () => ownStyle() || themesStyle()

export async function setStyle(id: string) {
  const patch: LookPatch = { menu: id || null }
  const said = `Right-click menu, style: ${id ? styleCalled(id) : "the theme's"}`
  try {
    await saveLook(said, patch, takeModel)
  } catch (e) {
    say(String(e), true)
  }
}

/** The menu itself, over this window, with options that do nothing. */
export async function tryMenu() {
  try {
    const r = await api.menu({ do: 'try' })
    if (r.ok === false) say(String(r.error), true)
  } catch (e) {
    say(String(e), true)
  }
}

type Pictures = Record<string, string>
const kept = new Map<string, Pictures>()
const KEEP = 6
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms))

/** Asks for them in the look this window has. One chosen a moment ago is on
 * its way there; if it never comes, they're of what is on, and aren't kept. */
async function draw(styles: string[], width: number, height: number, look: Record<string, string>, still: () => boolean): Promise<{ pictures: Pictures; right: boolean } | null> {
  for (let n = 0; still(); n++) {
    const right = n < 6
    const r = await api.menu({ do: 'pictures', styles, width, height, ...(right ? { look } : {}) })
    if (!r.ok) return null
    if (!r.other) return { right, pictures: Object.fromEntries(Object.entries(r.pictures as Pictures).map(([id, png]) => [id, `data:image/png;base64,${png}`])) }
    await wait(250)
  }
  return null
}

/** Pictures of these styles, as wide and high as they're shown, in the look
 * that's on; drawn again when that changes. None while Project Night Sky
 * isn't running, and until they're there. */
export function menuPictures(styles: () => string[], size: () => [number, number] | null) {
  const [there, setThere] = createSignal<Pictures>({})
  let asked = 0
  onCleanup(() => asked++)
  createEffect(() => {
    const [ids, at, values] = [styles(), size(), valuesOf('menu')]
    const theme = look().plain ? 'graphite' : themeOf('menu')
    const key = JSON.stringify([ids, at, theme, values])
    const mine = ++asked
    if (!at) return
    const had = kept.get(key)
    if (had) return void setThere(had)
    const now = Object.fromEntries([['theme', theme], ...['ink', 'panel', 'signal', 'font-ui'].filter((k) => values[k]).map((k) => [k, values[k]])])
    void draw(ids, Math.round(at[0] * devicePixelRatio), Math.round(at[1] * devicePixelRatio), now, () => mine === asked).catch(() => null).then((p) => {
      if (p?.right) {
        kept.set(key, p.pictures)
        if (kept.size > KEEP) kept.delete(kept.keys().next().value!)
      }
      if (mine === asked) setThere(p?.pictures ?? {})
    })
  })
  return there
}
