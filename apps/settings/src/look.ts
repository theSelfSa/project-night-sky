// The look, and saving a change to it: at once, with Undo.
import { api, type Appearance, type LookPatch, type Model } from './api'
import { undoable, say, type Act } from './components/ui'

export const lookOf = (m: Model): Appearance => m.appearance ?? { theme: 'graphite', values: {} }

/** `said`: what it's called in the list of changes. `more`: what's said and offered beside Undo. */
export async function saveLook(said: string, patch: LookPatch, onModel: (m: Model) => void, more: { text?: string; acts?: Act[] } = {}) {
  // Copies: what's in the window's own store stays there.
  const m = await api.lookKeep(JSON.parse(JSON.stringify(patch)), said)
  onModel(m)
  // A look you chose is one you want to see.
  if (m.appearance?.plain) api.ipc({ op: 'look', do: 'plain', on: false }).catch(() => {})
  // Kept as it was already, there's nothing of this to take back.
  if (typeof m.change === 'number') undoable(more.text ?? said, async () => onModel(await api.undoChange(m.change!)), more.acts)
  else say(more.text ?? said)
}
