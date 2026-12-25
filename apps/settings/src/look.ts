// A look being tried: drawn everywhere for a moment, saved only once you keep it.
import { createSignal } from 'solid-js'
import { api, type Appearance, type LookPatch, type Model } from './api'
import { say, settle, undoable } from './components/ui'

/** As long as the background app keeps it up by itself. */
export const TRY_S = 15

/** `said`: what it's called once it's kept, here and in the list of changes. */
type Trial = { name: string; said: string; patch: LookPatch; values: Record<string, string>; left: number }

const [trial, setTrial] = createSignal<Trial | null>(null)
export { trial }
let ticking: number | undefined
/** Only the newest of two quick choices counts. */
let asked = 0

const stop = () => {
  clearInterval(ticking)
  asked++
  setTrial(null)
  settle()
}

/** The look as it's shown: what's saved, with what's being tried over it. */
export const shownLook = (m: Model): Appearance => merged(m.appearance ?? { theme: 'graphite', values: {} }, trial()?.patch)

export function merged(saved: Appearance, patch?: LookPatch): Appearance {
  if (!patch) return saved
  const { sounds: _, ...look } = patch
  return { ...saved, ...look, theme: look.theme ?? saved.theme, glass: look.glass ?? ('glass' in look ? false : saved.glass), layers: 'layers' in look ? look.layers ?? {} : saved.layers } as Appearance
}

/** Shows a change to the look, and asks whether to keep it. */
export async function tryLook(name: string, change: LookPatch, onModel: (m: Model) => void, words = name) {
  const before = trial()
  const patch = { ...before?.patch, ...change }
  // Something else tried before this was kept goes with it.
  const said = before && Object.keys(before.patch).some((k) => !(k in change)) ? 'Your look: changed' : words
  const mine = ++asked
  try {
    const { values, shown } = await api.lookTry(patch)
    if (mine !== asked) return
    // With nothing on screen to look at there's nothing to wait for.
    if (!shown) {
      await saveLook(said, patch, onModel)
      return
    }
    setTrial({ name, said, patch, values, left: TRY_S })
    clearInterval(ticking)
    ticking = window.setInterval(() => {
      const t = trial()
      if (t && t.left > 1) setTrial({ ...t, left: t.left - 1 })
      else stop()
    }, 1000)
  } catch (e) {
    say(String(e), true)
  }
}

/** Saves a change to the look at once, with Undo. */
export async function saveLook(said: string, patch: LookPatch, onModel: (m: Model) => void) {
  const m = await api.lookKeep(patch, said)
  onModel(m)
  stop()
  // A look you chose is one you want to see.
  if (m.appearance?.plain) api.ipc({ op: 'look', do: 'plain', on: false }).catch(() => {})
  // Kept as it was already, there's nothing of this to take back.
  if (typeof m.change === 'number') undoable(said, async () => onModel(await api.undoChange(m.change!)))
  else say(said)
}

export async function keepLook(onModel: (m: Model) => void) {
  const t = trial()
  if (!t) return
  try {
    await saveLook(t.said, t.patch, onModel)
  } catch (e) {
    say(String(e), true)
  }
}

export function endLook() {
  if (!trial()) return
  stop()
  api.ipc({ op: 'look', do: 'end' }).catch(() => {})
}
