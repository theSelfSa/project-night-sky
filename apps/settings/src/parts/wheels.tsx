// The wheels, and what their Apps and Games rings hold.
import { For, Show, createEffect, createMemo, createSignal, on, onMount } from 'solid-js'
import { api, type Launcher } from '../api'
import { Sheet, focusSoon } from '../components/Sheet'
import { Icon, Toggle, focusAfter, follows } from '../components/ui'
import { whileInFront } from '../front'
import { model, save, tell } from '../store'
import { usedWords } from '../used'
import { WheelEditor } from './wheel-editor'

export const Wheels = WheelEditor

/** "C:\Games\Foo\foo.exe" → "Foo" (the folder says more than the file). */
function nameFrom(path: string) {
  const parts = path.split(/[\\/]/).filter(Boolean)
  const file = (parts.pop() ?? path).replace(/\.(exe|lnk|url)$/i, '')
  const folder = parts.pop() ?? ''
  const pick = /^(bin|x64|win64|binaries)$/i.test(folder) || !folder ? file : folder
  return pick.replace(/[-_.]+/g, ' ').replace(/\s+/g, ' ').trim()
}

function List(props: { items: Launcher[]; icon: string; onChange: (items: Launcher[]) => Promise<void>; onRemove: (index: number) => Promise<void>; empty: string }) {
  let rows: HTMLDivElement | undefined
  const button = (row: number, act: string) => rows?.querySelector<HTMLButtonElement>(`[data-row="${row}"] [data-act="${act}"]:not(:disabled)`)
  const move = async (i: number, by: number) => {
    const next = [...props.items]
    const [it] = next.splice(i, 1)
    next.splice(i + by, 0, it)
    await props.onChange(next)
    // Focus goes with the row, or to its other arrow at the end of the list.
    focusAfter(() => button(i + by, by < 0 ? 'up' : 'down') ?? button(i + by, by < 0 ? 'down' : 'up'))
  }
  const remove = async (i: number) => {
    await props.onRemove(i)
    focusAfter(() => button(i, 'remove') ?? button(i - 1, 'remove') ?? rows?.nextElementSibling?.querySelector('button'))
  }
  return (
    <div class="lines" ref={rows}>
      <Show when={props.items.length} fallback={<p class="empty-line">{props.empty}</p>}>
        <For each={props.items}>
          {(it, i) => (
            <div class="row" data-row={i()}>
              <div style={{ display: 'flex', gap: '12px', 'align-items': 'center', 'min-width': 0 }}>
                <Icon name={props.icon} />
                <div style={{ 'min-width': 0 }}>
                  <input ref={follows(() => it.name)} class="field bare" aria-label={`Name of ${it.name}`} value={it.name} onChange={(e) => props.onChange(props.items.map((x, j) => (j === i() ? { ...x, name: e.currentTarget.value.trim() || x.name } : x)))} />
                  <div class="s path can-copy">{it.path.replace(/^shell:AppsFolder\\/, 'Start menu · ')}</div>
                </div>
              </div>
              <div class="actions">
                <button class="btn quiet" aria-label={`Move ${it.name} up`} data-act="up" disabled={i() === 0} onClick={() => move(i(), -1)}><Icon name="arrowdown" style={{ transform: 'rotate(180deg)' }} /></button>
                <button class="btn quiet" aria-label={`Move ${it.name} down`} data-act="down" disabled={i() === props.items.length - 1} onClick={() => move(i(), 1)}><Icon name="arrowdown" /></button>
                <button class="btn quiet" aria-label={`Remove ${it.name}`} data-act="remove" onClick={() => remove(i())}><Icon name="x" /></button>
              </div>
            </div>
          )}
        </For>
      </Show>
    </div>
  )
}

const launch = () => model().launch
const clean = (items: Launcher[]) => items.map(({ name, path, art }) => (art ? { name, path, art } : { name, path }))
const put = async (key: string, value: unknown, said: string) => { await save([[['launch', key], value]], said) }
const RING = { apps: 'Apps ring', games: 'Games ring' }
const drop = (key: 'apps' | 'games', index: number) => put(key, clean(launch()[key]).filter((_, i) => i !== index), `${RING[key]}: ${launch()[key][index].name} removed`)
/** Adds a program from the PC to a ring. */
const browse = async (key: 'apps' | 'games') => {
  const path = await api.pickPath(false).catch(() => null)
  if (path) await put(key, clean([...launch()[key], { name: nameFrom(path), path }]), `${RING[key]}: ${nameFrom(path)} added`)
}

export function RingApps() {
  const [adding, setAdding] = createSignal(false)
  return (
    <>
      <List items={launch().apps} icon="apps" empty="Until you add some, the Apps ring shows the apps on your dock, pins first." onChange={(items) => put('apps', clean(items), 'Apps ring: changed')} onRemove={(i) => drop('apps', i)} />
      <div class="bar after">
        <button class="btn" onClick={() => setAdding(true)}>Add an app</button>
        <button class="btn quiet" onClick={() => browse('apps')}>Find it on this PC</button>
      </div>
      <Show when={adding()}>
        <AddApp
          have={launch().apps.map((a) => a.path.toLowerCase())}
          close={() => setAdding(false)}
          add={(app) => { setAdding(false); void put('apps', clean([...launch().apps, app]), `Apps ring: ${app.name} added`) }}
        />
      </Show>
    </>
  )
}

export function RingGames() {
  return (
    <>
      <List items={launch().games} icon="game" empty="Games outside Steam: add each one by its program." onChange={(items) => put('games', clean(items), 'Games ring: changed')} onRemove={(i) => drop('games', i)} />
      <div class="bar after"><button class="btn" onClick={() => browse('games')}>Add a game</button></div>
    </>
  )
}

/** Steam's own, each on the ring or not. */
export function SteamGames() {
  const [steam, setSteam] = createSignal<{ name: string; id: string; hidden: boolean }[]>([])
  createEffect(on(() => [launch().steam, launch().hide.join()], () => (launch().steam ? api.steamGames().then((g) => setSteam(g ?? [])).catch(() => setSteam([])) : setSteam([]))))
  const show = (name: string, shown: boolean) => {
    // Hiding goes by part of a name, so "Proton" covers every Proton version.
    const rest = launch().hide.filter((h) => !name.toLowerCase().includes(h.toLowerCase()))
    void put('hide', shown ? rest : [...rest, name], `Games ring: ${name} ${shown ? 'shown' : 'hidden'}`)
  }
  return (
    <span class="several">
      <For each={steam()} fallback={<span class="quiet-word">No Steam games found.</span>}>
        {(g) => <label class="one"><span>{g.name}</span><Toggle label={g.name} on={!g.hidden} onChange={(v) => show(g.name, v)} /></label>}
      </For>
    </span>
  )
}

/** What you use most, counted on this PC. */
export function MostUsed() {
  const [report, setReport] = createSignal<{ on: boolean; days: number; since: string | null; top: { what: string; count: number }[] } | null>(null)
  whileInFront(() => api.ipc({ op: 'usage', top: 12 }).then(setReport).catch(() => setReport(null)))
  const clear = async () => { const r = await tell({ op: 'usage_clear' }, 'Counts cleared'); if (r) setReport(r) }
  return (
    <Show when={report()?.top?.length} fallback={<p class="empty-line">{report() ? 'Nothing counted yet.' : 'It shows here while Project Night Sky runs.'}</p>}>
      <div class="lines">
        <For each={report()!.top}>{(t) => <div class="line"><div class="says"><div class="name">{usedWords(t.what).name}</div><Show when={usedWords(t.what).about}><div class="help">{usedWords(t.what).about}</div></Show></div><span class="from">{t.count}</span></div>}</For>
        <div class="bar after"><button class="btn quiet" onClick={clear}>Clear the counts</button><span class="quiet-word">Over {report()!.days} day{report()!.days === 1 ? '' : 's'}{report()!.since ? `, since ${report()!.since}` : ''}. Never sent anywhere.</span></div>
      </div>
    </Show>
  )
}

function AddApp(props: { have: string[]; close: () => void; add: (app: Launcher) => void }) {
  const [all, setAll] = createSignal<Launcher[] | null>(null)
  const [query, setQuery] = createSignal('')
  onMount(async () => setAll(await api.installedApps().catch(() => [])))
  const shown = createMemo(() => {
    const q = query().trim().toLowerCase()
    return (all() ?? []).filter((a) => !props.have.includes(a.path.toLowerCase()) && (!q || a.name.toLowerCase().includes(q)))
  })
  return (
    <Sheet label="Add an app" onClose={props.close}>
      <header>
        <div class="t">Add an app</div>
        <div class="s">Everything in your Start menu</div>
      </header>
      <input ref={focusSoon} class="field search" placeholder="Search" aria-label="Search your apps" value={query()} onInput={(e) => setQuery(e.currentTarget.value)} />
      <div class="list">
        <Show when={all()} fallback={<div class="group">Looking…</div>}>
          <For each={shown()} fallback={<div class="group">Nothing by that name.</div>}>
            {(a) => (
              <button class="choice" onClick={() => props.add(a)}>
                <Icon name="apps" />
                <span>{a.name}</span>
                <small />
              </button>
            )}
          </For>
        </Show>
      </div>
      <footer>
        <span style={{ flex: 1 }} />
        <button class="btn quiet" onClick={props.close}>Close</button>
      </footer>
    </Sheet>
  )
}
