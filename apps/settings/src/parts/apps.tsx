// Every app Project Night Sky knows, and the way to add more. Each opens its own page;
// most apps need nothing set at all.
import { For, Show, createMemo, createSignal, onMount } from 'solid-js'
import { api } from '../api'
import { Sheet } from '../components/Sheet'
import { Mark } from '../components/Mark'
import { Icon, Seg, say } from '../components/ui'
import { go } from '../go'
import { CONTEXT_ICONS } from '../model'
import { make, model } from '../store'
import { describeMatch } from './one-app'

export { default as OneApp } from './one-app'
export const AppNote = () => <></>

/** Players, the kinds whose apps nearly all play and pause with Space. */
const PLAYS = ['video', 'music']

export function AppList() {
  const [query, setQuery] = createSignal('')
  const [filter, setFilter] = createSignal('all')
  const [adding, setAdding] = createSignal(false)
  const [addingSite, setAddingSite] = createSignal(false)

  const apps = createMemo(() => {
    const q = query().toLowerCase()
    return model().apps
      .filter((a) => filter() === 'all' || a.context === filter())
      .filter((a) => !q || `${a.name} ${describeMatch(a)}`.toLowerCase().includes(q))
  })
  const contextOptions = () => model().contexts.map((c) => ({ key: c.key, name: c.name }))
  const kind = (key: string | null) => model().contexts.find((c) => c.key === key)?.name ?? 'By itself'

  return (
    <>
      <div class="bar">
        <input class="field" placeholder="Find an app" aria-label="Find an app" value={query()} onInput={(e) => setQuery(e.currentTarget.value)} />
        <Seg items={[{ value: 'all', label: 'All' }, ...model().contexts.map((c) => ({ value: c.key, label: c.name }))]} value={filter()} onChange={setFilter} />
        <span class="gap" />
        <button class="btn" onClick={() => setAddingSite(true)}>Add a website</button>
        <button class="btn" onClick={() => setAdding(true)}>Add an app</button>
      </div>
      <div class="lines">
        <For each={apps()} fallback={<p class="empty-line">{query().trim() ? `No apps match “${query().trim()}”.` : 'No apps of this kind yet.'}</p>}>
          {(app) => (
            <button class="sub-link" data-to={`apps/one/${app.name}`} onClick={() => go({ page: 'apps', which: app.name })}>
              <Icon name={CONTEXT_ICONS[app.context ?? 'work'] ?? 'apps'} />
              <span class="name">{app.name}</span>
              <span class="state">{kind(app.context)}<Show when={app.custom}>, yours</Show></span>
              <Mark name="go" size={16} />
            </button>
          )}
        </For>
      </div>

      <Show when={adding()}>
        <AddApp
          contexts={contextOptions()}
          close={() => setAdding(false)}
          add={(name, exe, ctx) => {
            setAdding(false)
            const space = PLAYS.includes(ctx)
            void make((what) => api.addApp(name, exe, ctx, space, what), `${name}: added`, space ? 'Space plays and pauses it' : '')
          }}
        />
      </Show>
      <Show when={addingSite()}>
        <AddSite
          contexts={contextOptions()}
          close={() => setAddingSite(false)}
          add={async (title, ctx) => {
            if (await make((what) => api.addSite(title, ctx, what), `${title.trim()}: added`)) setAddingSite(false)
          }}
        />
      </Show>
    </>
  )
}

function AddApp(props: { contexts: { key: string; name: string }[]; close: () => void; add: (name: string, exe: string, ctx: string) => void }) {
  const [list, setList] = createSignal<{ exe: string; title: string }[]>([])
  const [pick, setPick] = createSignal<{ exe: string; title: string } | null>(null)
  const [looked, setLooked] = createSignal(false)
  onMount(async () => {
    setList(await api.windows().catch(() => []))
    setLooked(true)
  })
  const browse = async () => {
    const path = await api.pickPath(false).catch(() => null)
    if (!path) return
    const exe = path.split(/[\\/]/).pop() ?? ''
    if (/\.exe$/i.test(exe)) setPick({ exe, title: '' })
    else say('That isn\'t a program. Pick a file that ends in .exe', true)
  }
  const name = (exe: string) => {
    const n = exe.replace(/\.exe$/i, '')
    return n.charAt(0).toUpperCase() + n.slice(1)
  }
  return (
    <Sheet label="Add an app" onClose={props.close}>
      <header>
        <div class="t">{pick() ? `What kind is ${name(pick()!.exe)}?` : 'Add an open app'}</div>
        <div class="s">{pick() ? 'Its keys and wheel are used whenever the app is in front' : 'Pick the app from what is open now'}</div>
      </header>
      <div class="list">
        <Show
          when={pick()}
          fallback={
            <For each={list()} fallback={<div class="group">{looked() ? 'Nothing else is open. Browse for the program instead.' : 'Looking…'}</div>}>
              {(w) => (
                <button class="choice" onClick={() => setPick(w)}>
                  <Icon name="window" />
                  <span>{name(w.exe)}</span>
                  <small>{w.title.slice(0, 40)}</small>
                </button>
              )}
            </For>
          }
        >
          <For each={props.contexts}>
            {(c) => (
              <button class="choice" onClick={() => props.add(name(pick()!.exe), pick()!.exe, c.key)}>
                <Icon name={CONTEXT_ICONS[c.key]} />
                <span>{c.name}</span>
                <small />
              </button>
            )}
          </For>
        </Show>
      </div>
      <footer>
        <Show when={pick()} fallback={<button class="btn quiet" onClick={browse}><Icon name="open_file" />Browse for a program</button>}>
          <button class="btn quiet" onClick={() => setPick(null)}><Icon name="back" />Back</button>
        </Show>
        <span style={{ flex: 1 }} />
        <button class="btn quiet" onClick={props.close}>Close</button>
      </footer>
    </Sheet>
  )
}

/** A website, by the words it puts in its tab title. */
function AddSite(props: { contexts: { key: string; name: string }[]; close: () => void; add: (title: string, ctx: string) => void }) {
  const [title, setTitle] = createSignal('')
  const [named, setNamed] = createSignal(false)
  const words = () => title().trim()
  const next = () => {
    if (words()) setNamed(true)
    else say('Type the words the site shows in its tab title', true)
  }
  return (
    <Sheet label="Add a website" onClose={props.close}>
      <header>
        <div class="t">{named() ? `What kind is ${words()}?` : 'Add a website'}</div>
        <div class="s">{named() ? 'Its keys and wheel are used while a tab with these words in its title is in front' : 'The words the site shows in its browser tab, such as Crunchyroll'}</div>
      </header>
      <div class="list">
        <Show
          when={named()}
          fallback={
            <div class="group">
              <input
                class="field"
                style={{ width: '100%' }}
                placeholder="Words in the tab title"
                aria-label="Words in the tab title"
                value={title()}
                onInput={(e) => setTitle(e.currentTarget.value)}
                onKeyDown={(e) => e.key === 'Enter' && next()}
                ref={(el) => setTimeout(() => el.focus())}
              />
            </div>
          }
        >
          <For each={props.contexts}>
            {(c) => (
              <button class="choice" onClick={() => props.add(words(), c.key)}>
                <Icon name={CONTEXT_ICONS[c.key]} />
                <span>{c.name}</span>
                <small>{PLAYS.includes(c.key) ? 'While it plays' : ''}</small>
              </button>
            )}
          </For>
        </Show>
      </div>
      <footer>
        <Show when={named()} fallback={<button class="btn" onClick={next}><Icon name="chevron" />Next</button>}>
          <button class="btn quiet" onClick={() => setNamed(false)}><Icon name="back" />Back</button>
        </Show>
        <span style={{ flex: 1 }} />
        <button class="btn quiet" onClick={props.close}>Close</button>
      </footer>
    </Sheet>
  )
}
