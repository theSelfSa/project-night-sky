// The Windhawk import: every mod found, each setting with the Project Night Sky setting
// and value it becomes, or why nothing. You tick what to bring over; nothing
// changes before Import. Windhawk itself is only read.
import { For, Show, createSignal } from 'solid-js'
import { Sheet } from './Sheet'
import { valueWords, ordered, pickKey, pickable, modLine, type WhMod, type WhRow } from '../windhawk'

type Props = {
  mods: WhMod[]
  /** The ticks it opens with. */
  picks: Set<string>
  /** Built-in feature names by id, for each mod's line. */
  names: Record<string, string>
  onDone: (picks: string[] | null) => void
}

/** One row: Windhawk's setting and value → Project Night Sky's setting and value, or the reason it stays. */
function Line(props: { mod: WhMod; row: WhRow; on: boolean; onTick: (on: boolean) => void }) {
  const from = () => (props.row.from.length ? props.row.from.join(' + ') : 'The mod itself')
  const to = () => props.row.to
  return (
    <label class={`wh-row${to() ? '' : ' none'}`}>
      <Show when={to() && pickable(props.row)} fallback={<span class="wh-tick" aria-hidden="true">{to()?.same ? '✓' : '–'}</span>}>
        <input type="checkbox" checked={props.on} onChange={(e) => props.onTick(e.currentTarget.checked)} aria-label={`${from()} to ${to()!.label}`} />
      </Show>
      <span class="wh-from"><code>{from()}</code><small>{props.row.was}</small></span>
      <Show when={to()} fallback={<span class="wh-why">{props.row.why}</span>}>
        <span class="wh-to">
          <span>{to()!.label}: <b>{valueWords(to()!.value)}</b></span>
          <small>{to()!.same ? 'Already so in Project Night Sky' : `Now ${valueWords(to()!.now)}`}{props.row.why ? ` · ${props.row.why}` : ''}</small>
        </span>
      </Show>
    </label>
  )
}

export default function WindhawkImport(props: Props) {
  const [picks, setPicks] = createSignal(new Set(props.picks))
  const tick = (key: string, on: boolean) => {
    const next = new Set(picks())
    if (on) next.add(key)
    else next.delete(key)
    setPicks(next)
  }
  const all = (m: WhMod, on: boolean) => {
    const next = new Set(picks())
    for (const r of m.rows.filter(pickable)) (on ? next.add(pickKey(m, r)) : next.delete(pickKey(m, r)))
    setPicks(next)
  }
  const count = () => picks().size
  return (
    <Sheet label="Import from Windhawk" wide onClose={() => props.onDone(null)}>
      <header>
        <div class="t">Import from Windhawk</div>
        <div class="s">Each Windhawk setting and what it becomes in Project Night Sky. Tick what to bring over; nothing changes until Import, and Windhawk itself is only read, never changed.</div>
      </header>
      <div class="list wh-list">
        <For each={props.mods}>
          {(m) => {
            const rows = ordered(m.rows)
            const carried = () => rows.carried.filter((r) => picks().has(pickKey(m, r))).length
            return (
              <section class="wh-mod" data-spot={m.name}>
                <div class="wh-head">
                  <div>
                    <div class="t">{m.name} <span class="badge">{m.id}{m.version ? ` ${m.version}` : ''}</span></div>
                    <div class="s">{modLine(m, props.names)}</div>
                  </div>
                  <Show when={rows.carried.length}>
                    <button class="btn quiet" onClick={() => all(m, carried() < rows.carried.length)}>{carried() < rows.carried.length ? 'Tick all' : 'Untick all'}</button>
                  </Show>
                </div>
                <For each={[...rows.carried, ...rows.same]}>{(r) => <Line mod={m} row={r} on={picks().has(pickKey(m, r))} onTick={(on) => tick(pickKey(m, r), on)} />}</For>
                <Show when={rows.not.length}>
                  <details class="wh-not">
                    <summary>Not carried over ({rows.not.length})</summary>
                    <For each={rows.not}>{(r) => <Line mod={m} row={r} on={false} onTick={() => {}} />}</For>
                  </details>
                </Show>
              </section>
            )
          }}
        </For>
      </div>
      <footer>
        <span class="muted" style={{ flex: 1 }}>{count() ? `${count()} setting${count() === 1 ? '' : 's'} ticked` : 'Nothing ticked'}</span>
        <button class="btn quiet" data-first onClick={() => props.onDone(null)}>Not now</button>
        <button class="btn" disabled={!count()} onClick={() => props.onDone([...picks()])}>Import</button>
      </footer>
    </Sheet>
  )
}
