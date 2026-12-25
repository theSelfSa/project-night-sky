// Every widget there is, and whole desktops ready-made or your own, each drawn
// on the wallpaper that's there now. A click adds one where there's room.
import { For, Show, createSignal } from 'solid-js'
import { say, undoable } from '../components/ui'
import { act, actSaid, askDesk, here, kinds, list, type Kind } from './live'
import { Shot } from './Shot'

const [group, setGroup] = createSignal('')

/** `onDrag`: takes over a tile that's dragged off, and says whether it did. */
export function Gallery(props: { onAdding?: (on: boolean) => void; onDrag?: (k: Kind, e: PointerEvent) => boolean }) {
  const shown = () => kinds()!.kinds.filter((k) => !group() || k.group === group())
  const add = async (k: Kind) => {
    const screen = here()?.screen
    props.onAdding?.(true)
    const done = await act({ do: 'add', kind: k.id, at: null }, screen)
    // The list that says so comes about now, before or after.
    setTimeout(() => props.onAdding?.(false), 400)
    if (!done.ok) return
    undoable(`${k.title} added`, () => act({ do: 'undo' }, screen))
  }
  return (
    <>
      <div class="wg-groups" role="group" aria-label="Kinds of widget">
        <button class="wg-word" classList={{ on: !group() }} aria-pressed={!group()} onClick={() => setGroup('')}>All</button>
        <For each={kinds()!.groups}>{(g) => <button class="wg-word" classList={{ on: group() === g }} aria-pressed={group() === g} onClick={() => setGroup(g)}>{g}</button>}</For>
      </div>
      <Show when={here()?.full}><p class="wg-note">The desktop is full. Remove a widget to add another.</p></Show>
      <div class="wg-tiles">
        <For each={shown()}>{(k) => {
          let from: PointerEvent | undefined
          let dragged = false
          return (
            <button
              class="wg-tile" disabled={here()?.full} aria-label={`Add ${k.title}, ${k.name}`}
              onPointerDown={(e) => { from = e.button === 0 ? e : undefined; dragged = false }}
              onPointerMove={(e) => { if (from && !dragged && props.onDrag && Math.hypot(e.clientX - from.clientX, e.clientY - from.clientY) > 8) dragged = props.onDrag(k, e) }}
              onPointerUp={() => { from = undefined }}
              onClick={() => { if (!dragged) void add(k) }}
            >
              <Shot of={{ of: 'kind', name: k.id }} shape={4 / 3} /><span>{k.styles && !group() ? `${k.group}: ${k.name}` : k.name}</span>
            </button>
          )
        }}</For>
      </div>
    </>
  )
}

/** Whole desktops: the ones Project Night Sky brings, and the ones you kept. */
export function Desktops() {
  const [naming, setNaming] = createSignal(false)
  const s = () => here()
  const shape = () => (s() ? s()!.size[0] / s()!.size[1] : 1.6)
  const load = async (name: string) => {
    const screen = s()?.screen
    const done = await askDesk({ do: 'load', name, screen }).catch((e) => ({ ok: false, error: String(e) }))
    if (!done.ok) return say(done.error ?? "That didn't work", true)
    undoable(`${name} is on your desktop`, () => act({ do: 'undo' }, screen))
  }
  const keep = async (name: string) => {
    setNaming(false)
    if (!name.trim()) return
    const done = await askDesk({ do: 'save', name: name.trim(), screen: s()?.screen }).catch((e) => ({ ok: false, error: String(e) }))
    say(done.ok ? `Kept as ${name.trim()}` : done.error ?? "That didn't work", !done.ok)
  }
  const [going, setGoing] = createSignal('')
  const forget = async (name: string) => {
    if (going() !== name) {
      setGoing(name)
      setTimeout(() => setGoing(''), 4000)
      return
    }
    setGoing('')
    const done = await askDesk({ do: 'forget', name }).catch(() => ({ ok: false }))
    if (done.ok) say(`${name} is deleted`)
  }
  return (
    <>
      <h3>Yours</h3>
      <Show when={naming()} fallback={<button class="btn" disabled={!s()?.widgets.length} onClick={() => setNaming(true)}>Keep this desktop</button>}>
        <form class="wg-naming" onSubmit={(e) => { e.preventDefault(); void keep(new FormData(e.currentTarget).get('name') as string) }} onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); setNaming(false) } }}>
          <input class="field" name="name" maxLength={40} placeholder="Its name" aria-label="Its name" ref={(el) => requestAnimationFrame(() => el.focus())} />
          <button class="btn primary" type="submit">Keep</button><button class="btn quiet" type="button" onClick={() => setNaming(false)}>Cancel</button>
        </form>
      </Show>
      <Show when={list()?.saved.length} fallback={<p class="wg-note">Keep the desktop as it is now, and come back to it with one click.</p>}>
        <div class="wg-tiles">
          <For each={list()!.saved}>{(d) => (
            <div class="wg-kept">
              <button class="wg-tile" classList={{ on: s()?.set === `saved:${d.name}` }} onClick={() => void load(d.name)}><Shot of={{ of: 'saved', name: d.name }} shape={shape()} depends={String(d.widgets)} /><span class="cut" title={d.name}>{d.name}</span></button>
              <button class="btn small" classList={{ quiet: going() !== d.name, danger: going() === d.name }} aria-label={`Delete ${d.name}`} onClick={() => void forget(d.name)}>{going() === d.name ? 'Click again to delete' : 'Delete'}</button>
            </div>
          )}</For>
        </div>
      </Show>
      <h3>Ready-made</h3>
      <div class="wg-tiles">
        <For each={kinds()!.ready}>{(name) => <button class="wg-tile" classList={{ on: s()?.set === name }} aria-pressed={s()?.set === name} onClick={() => void actSaid({ do: 'ready', name }, `${name} is on your desktop`, s()?.screen)}><Shot of={{ of: 'ready', name }} shape={shape()} /><span>{name}</span></button>}</For>
      </div>
    </>
  )
}
