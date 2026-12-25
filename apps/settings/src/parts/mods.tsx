// Your mods: each on or off with how it's running, and its own page, made from
// what it asks for. Turning one on asks for what it needs first, a switch for each.
import { For, Show, createResource, createSignal } from 'solid-js'
import { api } from '../api'
import SchemaForm from '../components/SchemaForm'
import { Sheet, ask } from '../components/Sheet'
import { Mark } from '../components/Mark'
import { Row, Toggle, say } from '../components/ui'
import { whileInFront } from '../front'
import { go, goUp } from '../go'
import { statusLine, type ModInfo, type ModStatus, type Permission } from '../modschema'
import { make, takeModel } from '../store'
import WindhawkImport from '../components/WindhawkImport'
import { defaultPicks, entryLine, type WhScan } from '../windhawk'

// Read once and again after a change; every part of the page looks at the same ones.
const [mods, setMods] = createSignal<ModInfo[] | null>(null)
const [status, setStatus] = createSignal<Record<string, ModStatus> | null>(null)
const read = () => api.modsList().then((list) => setMods(list ?? [])).catch((e) => say(String(e), true))
/** How each mod is running; null when Project Night Sky isn't. */
const askStatus = () =>
  api
    .ipc({ op: 'mods_status' })
    .then((r: { mods?: ModStatus[] } | null) => setStatus(Object.fromEntries((r?.mods ?? []).map((m) => [m.id, m]))))
    .catch(() => setStatus(null))
export const byId = (id: string) => mods()?.find((m) => m.id === id)
const called = (m: ModInfo) => m.manifest?.name ?? m.id

/** The permission sheet: a switch for each, the strong ones first and marked. */
function Grant(props: { mod: ModInfo; onDone: (granted: string[] | null) => void }) {
  const wanted = [...(props.mod.permissions ?? [])].sort((a, b) => Number(b.strong) - Number(a.strong))
  // What was granted before stays; what's new starts on unless it's strong.
  const [on, setOn] = createSignal(new Set(wanted.filter((p) => p.granted || !p.strong).map((p) => p.name)))
  const flip = (p: Permission, yes: boolean) => {
    const next = new Set(on())
    if (yes) next.add(p.name)
    else next.delete(p.name)
    setOn(next)
  }
  const name = props.mod.manifest?.name ?? props.mod.id
  return (
    <Sheet label={`Turn on ${name}`} onClose={() => props.onDone(null)}>
      <header>
        <div class="t">Turn on {name}?</div>
        <div class="s">{props.mod.manifest?.author ? `By ${props.mod.manifest.author}. ` : ''}It asks to be able to do these. What you switch off, it can't.</div>
      </header>
      <div class="list">
        <For each={wanted}>
          {(p) => (
            <Row title={p.words} sub={p.strong ? 'A strong one: only for a mod you trust.' : undefined}>
              <Toggle on={on().has(p.name)} label={p.words} onChange={(yes) => flip(p, yes)} />
            </Row>
          )}
        </For>
      </div>
      <footer>
        <span style={{ flex: 1 }} />
        <button class="btn quiet" data-first onClick={() => props.onDone(null)}>Not now</button>
        <button class="btn" onClick={() => props.onDone(wanted.filter((p) => on().has(p.name)).map((p) => p.name))}>Turn on</button>
      </footer>
    </Sheet>
  )
}

function useMods() {
  const [granting, setGranting] = createSignal<ModInfo | null>(null)
  void read()
  whileInFront(askStatus, 5000)

  const setOn = async (m: ModInfo, on: boolean, granted: string[]) => {
    await make((what) => api.setModOn(m.id, on, granted, what), `${called(m)}: ${on === m.on ? 'what it can do' : on ? 'on' : 'off'}`)
    await read()
    setTimeout(askStatus, 600)
  }

  /** On asks for its permissions first; off just goes off, keeping what was granted. */
  const turn = (m: ModInfo, on: boolean) => {
    if (on && m.permissions?.length) setGranting(m)
    else setOn(m, on, m.granted)
  }

  const granted = async (list: string[] | null) => {
    const m = granting()
    setGranting(null)
    if (m && list) await setOn(m, true, list)
  }

  /** One permission on or off from the mod's page; the mod starts again with it. */
  const grant = (m: ModInfo, p: Permission, yes: boolean) => {
    const now = new Set(m.granted)
    if (yes) now.add(p.name)
    else now.delete(p.name)
    setOn(m, m.on, [...now])
  }

  const save = async (id: string, key: string, value: unknown) => {
    try {
      const m = byId(id)
      const field = m?.manifest?.settings.find((f) => f.key === key)
      const note = await api.setModValue(id, key, value, `${m ? called(m) : id}, ${(field?.label ?? key).toLowerCase()}: ${value === null ? 'as it came' : typeof value === 'boolean' ? (value ? 'on' : 'off') : 'changed'}`)
      say(note ?? 'Saved')
    } catch (e) {
      say(String(e), true)
    }
    // Read back either way: the box shows what was kept.
    read()
  }

  const restart = async (id: string) => {
    try {
      await api.ipc({ op: 'mod_restart', id })
      say('Starting again')
    } catch (e) {
      say(String(e), true)
    }
    setTimeout(askStatus, 600)
  }

  /** Takes a mod out, once you say so: its folder and what it stored go to the recycle bin. */
  const remove = async (m: ModInfo) => {
    const name = called(m)
    const yes = await ask({ title: `Remove ${name}?`, body: `Its folder and what it stored go to the recycle bin, and its settings go with it. Adding it again starts it fresh.`, yes: 'Remove', no: 'Keep it' })
    if (!yes) return
    try {
      takeModel(await api.removeMod(m.id, `${name}: removed`))
      goUp()
      say(`${name} removed`)
    } catch (e) {
      say(String(e), true)
    }
    await read()
  }

  /** Brings a mod in from a zip or a folder; one already there is replaced only once you say so. */
  const add = async (folder: boolean) => {
    const path = await api.pickPath(folder)
    if (!path) return
    const bring = (replace: boolean) => api.importMod(path, replace)
    try {
      let done: { id: string; name: string; replaced: boolean }
      try {
        done = await bring(false)
      } catch (e) {
        const text = String(e)
        if (!text.startsWith('exists:')) throw e
        const name = text.slice('exists:'.length)
        const yes = await ask({ title: `Replace ${name}?`, body: `${name} is already in your mods. Its settings and what you granted stay.`, yes: 'Replace', no: 'Keep the one I have' })
        if (!yes) return
        done = await bring(true)
      }
      say(done.replaced ? `${done.name} replaced` : `${done.name} added. Turn it on below.`)
      await read()
    } catch (e) {
      say(String(e), true)
    }
  }

  /** The row's words: how it's doing, then its description. */
  const rowWords = (m: ModInfo) => {
    const s = statusLine(m, status()?.[m.id] ?? null, status() !== null)
    return { text: `${s.text}${m.manifest?.description ? ` · ${m.manifest.description}` : ''}`, bad: s.bad, stopped: s.stopped }
  }

  return { granting, granted, turn, grant, save, restart, remove, add, rowWords }
}

export function ModList() {
  const it = useMods()
  return (
    <>
      <Show when={it.granting()} keyed>{(m) => <Grant mod={m} onDone={it.granted} />}</Show>
      <Show when={mods()} fallback={<p class="empty-line">Reading your mods…</p>}>
        <div class="lines">
          <For each={mods()} fallback={<p class="empty-line">None yet. A mod is a small program that adds to Project Night Sky. Each runs on its own with only what you let it use.</p>}>
            {(m) => {
              const runs = !m.problems.length && !m.compatible
              const words = () => it.rowWords(m)
              return (
                <div class="line">
                  <div class="says">
                    <div class="name">{m.manifest?.name ?? m.id}</div>
                    <div class="help" classList={{ trouble: words().bad }}>{words().text}</div>
                  </div>
                  <Show when={words().stopped}><button class="btn small" onClick={() => it.restart(m.id)}>Start again</button></Show>
                  <Show when={runs}>
                    <button class="btn small quiet" data-to={`mods/one/${m.id}`} onClick={() => go({ page: 'mods', which: m.id })}>{m.manifest!.settings.length ? 'Settings' : 'About it'}</button>
                    <Toggle on={m.on} label={m.manifest!.name} onChange={(on) => it.turn(m, on)} />
                  </Show>
                </div>
              )
            }}
          </For>
        </div>
      </Show>
      <div class="bar after">
        <button class="btn" onClick={() => it.add(false)}>Add a mod</button>
        <button class="btn quiet" onClick={() => it.add(true)}>Add from a folder</button>
        <button class="btn quiet" onClick={() => api.open('mods')}>Open the mods folder</button>
        <button class="btn quiet" onClick={() => void read()}>Look again</button>
      </div>
    </>
  )
}

export function OneMod(props: { id: string }) {
  const it = useMods()
  const Up = () => <button class="up" onClick={goUp}><Mark name="back" size={15} />Mods</button>
  return (
    <main class="page" data-page="mods">
      <Show when={it.granting()} keyed>{(m) => <Grant mod={m} onDone={it.granted} />}</Show>
      <Show when={mods()}>
        <Show when={byId(props.id)?.manifest && byId(props.id)} keyed fallback={<><header class="head"><div class="titles"><Up /><h1>{props.id}</h1></div></header><p class="lead">It isn't in your mods any more.</p></>}>
          {(m) => {
            const now = () => status()?.[m.id] ?? null
            const words = () => statusLine(m, now(), status() !== null)
            return (
              <>
                <header class="head">
                  <div class="titles"><Up /><h1>{m.manifest!.name}</h1></div>
                  <div class="tools"><span class="main-switch"><span aria-hidden="true">{m.on ? 'On' : 'Off'}</span><Toggle on={m.on} label={m.manifest!.name} onChange={(on) => it.turn(m, on)} /></span></div>
                </header>
                <p class="lead">{m.manifest!.description} Version {m.manifest!.version}, by {m.manifest!.author}.<Show when={m.manifest!.homepage}> <a href={m.manifest!.homepage} target="_blank" rel="noreferrer">Its page</a></Show></p>
                <Show when={words().bad || now()?.error}>
                  <div class="notice" role="status"><span>{words().text}<Show when={now()?.error?.includes('\n')}><br /><span class="mono can-copy">{now()!.error!.split('\n').slice(1).join('\n')}</span></Show></span><Show when={words().stopped}><button class="btn small" onClick={() => it.restart(m.id)}>Start again</button></Show></div>
                </Show>
                <Show when={m.notes?.length}><p class="notice">Some of its settings in your file didn't fit, so its own are used: {m.notes!.join('; ')}</p></Show>
                <Show when={m.manifest!.settings.length}>
                  <div class="box">
                    <SchemaForm fields={m.manifest!.settings} values={m.values ?? {}} stored={m.stored ?? {}} onSave={(key, value) => it.save(m.id, key, value)} onReset={(key) => it.save(m.id, key, null)} pickPath={api.pickPath} />
                  </div>
                </Show>
                <Show when={m.permissions?.length}>
                  <section>
                    <h2>What it can do</h2>
                    <div class="box"><For each={m.permissions}>{(p) => <Row title={p.words} sub={p.strong ? 'A strong one: only for a mod you trust.' : undefined}><Toggle on={p.granted} label={p.words} onChange={(yes) => it.grant(m, p, yes)} /></Row>}</For></div>
                  </section>
                </Show>
                <p class="foot"><button class="link" onClick={() => it.remove(m)}>Remove this mod</button></p>
              </>
            )
          }}
        </Show>
      </Show>
    </main>
  )
}

export function Windhawk() {
  const [scan, { refetch }] = createResource<WhScan | null>(() => api.windhawkScan().catch(() => null))
  const [builtins] = createResource(() => api.modsBuiltins().then((b) => b ?? []).catch(() => []))
  const [importing, setImporting] = createSignal(false)
  const there = () => { const s = scan(); return s?.installed ? s : null }
  /** Brings over what was ticked; nothing changes before. */
  const bring = async (picks: string[] | null) => {
    setImporting(false)
    if (!picks?.length) return
    try {
      takeModel(await api.windhawkImport(picks))
      say(`Brought over ${picks.length} setting${picks.length === 1 ? '' : 's'}`)
    } catch (e) {
      say(String(e), true)
    }
    void refetch()
  }
  return (
    <Show when={there()} fallback={<span class="quiet-word">{scan.loading ? 'Looking…' : "Windhawk isn't installed"}</span>}>
      <span class="quiet-word">{entryLine(there()!)}</span>
      <button class="btn" onClick={() => setImporting(true)}>{there()!.record ? 'Import again' : 'Import'}</button>
      <Show when={importing()}><WindhawkImport mods={there()!.mods} picks={defaultPicks(there()!.mods)} names={Object.fromEntries((builtins() ?? []).map((b) => [b.id, b.name]))} onDone={bring} /></Show>
    </Show>
  )
}
