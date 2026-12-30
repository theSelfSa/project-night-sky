// The wallpaper: how it changes, its folders, what's fetched, the live scenes,
// Wallpaper Engine and Lively, and the picker with its transitions.
import { For, Show, createEffect, createResource, createSignal, on, onCleanup } from 'solid-js'
import { api } from '../api'
import { Choice, ColourField, FoldersField, type Option } from '../components/fields'
import { Interval } from '../components/Interval'
import { PickerStyles } from '../components/PickerStyles'
import { NumberBox, Row, Seg, Select, TextBox, Toggle, follows, say } from '../components/ui'
import { whileInFront } from '../front'
import { NIGHTSKY, FAMILIES, PLAIN_FADE, STUDIO_MS, effectName, familyOf, ownLength } from '../paperfx'
import { SHUFFLE } from '../pickers'
import { change, get, hasDial, model, save } from '../store'
import { builtOf, originOf, player, transitionName, type Player, type Shaders } from '../wallgl'
import { Thumb, wall } from './pictures'

const status = () => api.wallpaper({ do: 'status' }).catch(() => ({}) as any)

// ---- changing by itself

const every = () => (get('launch.wallpaper_seconds') > 0 ? get('launch.wallpaper_seconds') : (get('launch.wallpaper_minutes') ?? 0) * 60)
export function ChangesItself() {
  const sets = () => (model().wallpaper_sets ?? []).length > 0
  const set = (seconds: number) =>
    save([[['launch', 'wallpaper_seconds'], seconds || null], ...(get('launch.wallpaper_minutes') ? [[['launch', 'wallpaper_minutes'], null] as [string[], unknown]] : [])], seconds ? 'Changes by itself: on' : 'Changes by itself: off')
  return (
    <Show when={!sets()} fallback={<span class="quiet-word">Your sets decide</span>}>
      <Interval label="Changes by itself" off seconds={every()} onChange={set} />
    </Show>
  )
}

export function KeepWallpaper() {
  const [kept, setKept] = createSignal(false)
  whileInFront(() => api.wallpaper({ do: 'everyday' }).then((s) => setKept(!!s?.kept)).catch(() => {}))
  const flip = async (on: boolean) => { if (await wall({ do: 'pin' }, on ? 'It stays until you let it go' : 'Let go')) setKept(on) }
  return <Toggle on={kept()} onChange={flip} />
}

// ---- folders and the picture on the screen

const key = (f: string) => f.trim().replaceAll('/', '\\').replace(/\\+$/, '').toLowerCase()
export function WallFolders() {
  // Two lists, one to look at: [launch]'s own, from before, and the sources',
  // where a folder goes now.
  const mine = (): string[] => get('launch.wallpapers') ?? []
  const added = (): string[] => get('wallpaper_sources.folders') ?? []
  const all = () => [...mine(), ...added()].filter((f, i, list) => f.trim() && list.findIndex((o) => key(o) === key(f)) === i)
  const set = (next: string[]) => {
    const has = (f: string) => next.some((n) => key(n) === key(f))
    const fresh = next.filter((f) => !all().some((o) => key(o) === key(f)))
    const [left, theirs] = [mine().filter(has), [...added().filter(has), ...fresh]]
    void save([...(left.length !== mine().length ? [[['launch', 'wallpapers'], left] as [string[], unknown]] : []), ...(theirs.join() !== added().join() ? [[['wallpaper_sources', 'folders'], theirs] as [string[], unknown]] : [])], `Your wallpaper folders: ${fresh.length ? 'one added' : 'one taken out'}`)
  }
  return <FoldersField value={all()} none="None yet: the folder your wallpaper is in, or Windows' own pictures" onChange={set} onAdd={(path) => void wall({ do: 'folder', path })} />
}

export const FillColour = () => (
  <ColourField value={get('wallpaper.fill')} words={[[null, 'As Windows has it'], ['edge', "The picture's own edge"], ['theme', "The theme's colour"]]} start="#202020" onChange={(v) => void change('wallpaper.fill', v)} />
)

export function ImportHeic() {
  const [went, setWent] = createSignal('')
  const bring = async () => {
    const heic = await api.pickPath(false).catch(() => null)
    if (!heic) return
    const folder = await api.pickPath(true).catch(() => null)
    if (!folder || !(await wall({ do: 'import', heic, folder }))) return
    setWent('Bringing it in…')
    for (const ms of [800, 1600, 3200, 6400]) {
      await new Promise((r) => setTimeout(r, ms))
      const s = await status()
      if (s?.imported) return setWent(s.imported.ok ? 'It’s in your wallpapers' : String(s.imported.error))
    }
  }
  return <><Show when={went()}><span class="quiet-word">{went()}</span></Show><button class="btn" onClick={bring}>Choose the file</button></>
}

export function NextOnline() {
  const [now, { refetch }] = createResource(status)
  const credit = () => now()?.credit
  return (
    <>
      <span class="quiet-word">
        <Show when={now()?.trouble} fallback={<Show when={credit()}>{[credit().title, credit().credit].filter(Boolean).join(', by ')}</Show>}>{now()!.trouble.provider}: {now()!.trouble.said}</Show>
      </span>
      <Show when={credit()?.link}><button class="btn small quiet" onClick={() => api.open(credit().link)}>About it</button></Show>
      <Show when={credit()}><button class="btn small quiet" onClick={() => void wall({ do: 'keep' }, 'Kept: it stays when older ones go')}>Keep it</button></Show>
      <button class="btn" onClick={async () => { if (await wall({ do: 'next_online' }, 'Fetching it…')) setTimeout(refetch, 4000) }}>Fetch one</button>
    </>
  )
}

// ---- live

const SCENES: Option[] = [['', 'Off'], ['mesh', 'Mesh'], ['aurora', 'Aurora'], ['sun', 'Solar sky'], ['ink', 'Ink'], ['synth', 'Synth grid'], ['hud', 'HUD']]
const [live, setLive] = createSignal<any>({})
export function Scenes() {
  // How it stands is only worth asking while a scene is on.
  whileInFront(() => status().then((s) => setLive(s ?? {})), 4000)
  const said = () => {
    if (live().live?.gave_up) return `It ended three times${live().live.trouble ? `: ${live().live.trouble}` : ''}. Choose it again to retry.`
    const s = live().live?.screens?.[0]
    return !get('live.scene') || !s ? '' : s.mode === 'run' ? `Playing, ${s.fps} pictures a second` : `Resting${s.why ? `: ${s.why}` : ''}`
  }
  return <><Show when={said()}><span class="quiet-word">{said()}</span></Show><Choice options={SCENES} value={get('live.scene') ?? ''} onChange={(v) => void change('live.scene', v)} /></>
}

/** The same everywhere, or each screen its own, or none on some. */
export function LiveScreens() {
  const own = () => (get('live.screen') ?? {}) as Record<string, string>
  const screens = () => [...new Set<string>([...(live().live?.screens ?? []).map((s: any) => s.screen as string), ...Object.keys(own())])]
  const set = (screen: string, scene: string | null, n: number) => void save([[['live', 'screen', screen], scene]], `Live wallpaper on screen ${n}: ${scene === null ? 'as the others' : (SCENES.find(([v]) => v === scene)?.[1] ?? scene).toLowerCase()}`)
  return (
    <Show when={screens().length > 1} fallback={<span class="quiet-word">You have one screen</span>}>
      <span class="chips">
        <For each={screens()}>
          {(s, i) => <label class="one"><span>Screen {i() + 1}</span><Choice label={`Screen ${i() + 1}`} options={[[null, 'The same'], ...SCENES.map(([v, l]): Option => [v, v ? l : 'None'])]} value={own()[s] ?? null} onChange={(v) => set(s, v, i() + 1)} /></label>}
        </For>
      </span>
    </Show>
  )
}

const RESTS = ['live.pause_covered', 'live.pause_full_screen', 'live.pause_locked', 'live.freeze_remote', 'live.freeze_saver']
/** The five below, at once. */
export function LivePause() {
  const on = () => RESTS.filter((id) => get(id)).length
  return (
    <>
      <Show when={on() && on() < RESTS.length}><span class="quiet-word">{on()} of {RESTS.length}</span></Show>
      <Toggle on={on() > 0} onChange={(v) => void save(RESTS.map((id) => [id.split('.'), v ? null : false]), `Live wallpaper, rest when you can't see it: ${v ? 'on' : 'off'}`)} />
    </>
  )
}

export const LockScene = () => {
  const [now] = createResource(status)
  const no = () => now()?.lock_picture_mode === false
  return (
    <>
      <Show when={no()}><span class="quiet-word">Set Windows' lock screen to Picture first</span></Show>
      <Toggle busy={no() || !!get('lock.on')} on={!!get('live.lock_image')} onChange={(v) => void change('live.lock_image', v)} />
    </>
  )
}

// ---- Wallpaper Engine and Lively

/** One of the things an item lets you change, as the item describes it. */
function Prop(props: { p: any; onSet: (value: unknown) => void }) {
  const p = () => props.p
  return (
    <Show when={p().shows && !['group', 'groupend', 'layout', 'other', 'file', 'directory'].includes(p().kind)}>
      <Row title={p().label || p().key} sub={p().ours ? 'Your choice' : undefined}>
        {p().kind === 'bool' ? <Toggle on={!!p().value} onChange={props.onSet} />
        : p().kind === 'slider' ? <NumberBox value={Number(p().value ?? 0)} min={p().extra?.min ?? 0} max={p().extra?.max ?? 100} step={p().extra?.step ?? (p().extra?.fraction ? 0.01 : 1)} onSave={props.onSet} />
        : p().kind === 'color' ? <input ref={follows(() => p().value)} type="color" aria-label={p().label} value={typeof p().value === 'string' && p().value.startsWith('#') ? p().value : '#ffffff'} onChange={(e) => props.onSet(e.currentTarget.value)} />
        : p().kind === 'combo' ? <Choice options={(p().extra ?? []).map((o: any): Option => [String(o.value), o.label])} value={String(p().value ?? '')} onChange={props.onSet} />
        : <TextBox value={String(p().value ?? '')} onSave={props.onSet} />}
      </Row>
    </Show>
  )
}

function Items(props: { items: any[]; on?: string; off?: boolean; onPick: (id: string) => void }) {
  return (
    <div class="tiles">
      <For each={props.items}>
        {(i) => (
          <button class="tile" disabled={props.off} aria-pressed={props.on === i.id} classList={{ on: props.on === i.id }} title={i.title} onClick={() => props.onPick(i.id)}>
            <Thumb path={i.preview} class="wide" />
            <span class="cut">{i.title}</span>
          </button>
        )}
      </For>
    </div>
  )
}

export function EngineItems() {
  const [now, { refetch }] = createResource(status)
  const engine = () => now()?.engine ?? {}
  const lively = () => now()?.lively ?? {}
  const screen = () => engine().screens?.[0]?.screen as string | undefined
  const [library, { refetch: reread }] = createResource(() => (get('wallpaper_engine.show') && now() ? screen() ?? '' : null), (s) => api.wallpaper({ do: 'engine_library', ...(s ? { screen: s } : {}) }).catch(() => ({}) as any))
  const [chosen, setChosen] = createSignal<string | null>(null)
  const current = () => (library()?.items ?? []).find((i: any) => i.id === (chosen() ?? engine().screens?.[0]?.item))
  const again = () => setTimeout(() => { void refetch(); void reread() }, 1500)
  return (
    <>
      <Show when={engine().installed} fallback={<p class="empty-line">{now.loading ? 'Looking…' : engine().shown === false ? 'Turn on Show Wallpaper Engine’s to choose one here.' : now()?.engine ? 'Wallpaper Engine isn’t installed.' : 'They show here while Project Night Sky runs.'}</p>}>
        <Show when={!engine().running}><p class="empty-line">Wallpaper Engine isn't running. Start it to put one up.</p></Show>
        <Show when={engine().hidden_by_rating}><p class="empty-line">{engine().hidden_by_rating} hidden by your content rating.</p></Show>
        <Items items={library()?.items ?? []} on={current()?.id} onPick={setChosen} />
        <Show when={current()}>
          <div class="bar after">
            <button class="btn" disabled={!engine().running} onClick={async () => { if (await wall({ do: 'engine_open', id: current()!.id, ...(screen() ? { screen: screen() } : {}) }, 'Opening in Wallpaper Engine')) again() }}>Set as wallpaper</button>
            <Show when={screen()}><button class="btn quiet" disabled={!engine().running} onClick={async () => { if (await wall({ do: 'engine_close', screen: screen() }, 'Closed')) again() }}>Close Wallpaper Engine's</button></Show>
          </div>
          <Show when={screen() && engine().screens?.[0]?.item === current()!.id}>
            <div class="folded">
              <For each={current()!.props}>{(p: any) => <Prop p={p} onSet={async (value) => { await wall({ do: 'engine_prop', id: current()!.id, screen: screen(), key: p.key, value }); void reread() }} />}</For>
            </div>
          </Show>
        </Show>
      </Show>
      <Show when={lively().installed}>
        <h3>Lively</h3>
        <Show when={!lively().running}><p class="empty-line">Lively isn't running. Start it to put one up.</p></Show>
        <Items items={lively().items ?? []} off={!lively().running || !screen()} onPick={(id) => void wall({ do: 'lively_open', id, screen: screen() }, 'Set in Lively')} />
        <div class="bar after"><button class="btn quiet" disabled={!lively().running} onClick={() => void wall({ do: 'lively_close' }, 'Closed')}>Close Lively's</button></div>
      </Show>
    </>
  )
}

// ---- the picker and its transitions

export function PickerStyle() {
  const shuffles = () => get('wallpaper.picker') === SHUFFLE
  return (
    <>
      <div class="bar">
        <Seg items={[{ value: 'one', label: 'One style' }, { value: SHUFFLE, label: 'A new one each time' }]} value={shuffles() ? SHUFFLE : 'one'} onChange={(v) => void change('wallpaper.picker', v === SHUFFLE ? SHUFFLE : null)} />
        <Show when={shuffles()}><span class="quiet-word">Click a style to use it or leave it out.</span></Show>
      </div>
      <PickerStyles value={get('wallpaper.picker')} among={get('wallpaper.pickers')} onChange={(v) => void change('wallpaper.picker', v)} onAmong={(v) => void save([[['wallpaper', 'pickers'], v]], 'Wallpaper picker, styles: changed')} />
    </>
  )
}

const PICKER_KEYS: [string, string, boolean?][] = [
  ['Mouse', 'The wheel moves, a click picks and a double click sets. Rest on a picture to see it small. Right-click for its menu. Drag one onto a screen in the map to put it there.'],
  ['Moving', 'Arrows move, Enter sets and closes, Esc closes and changes nothing. Hold Space to preview.'],
  ['Letters', 'T transition, S style, F favourite, C or Insert ticks it for changing by itself, R somewhere at random, O order, H the hidden ones.'],
  ['Screens and more', '1 to 9 choose a screen and A all of them. Tab changes where they come from, your sets among them. F2 chooses a folder.'],
  ['Its subject', 'U chooses a cutout of the picture (a PNG of its subject on a clear background) and Delete forgets it.'],
  ['Searching', 'Anything else you type searches. #red, #warm or #dark filter by colour.'],
  ['Dial', 'Turn to move, press to set and close, press and turn for the transition. Hold the lower right key to preview, tap it for the menu. Top left: where from. Top right: order. Upper sides: favourite and shuffle. Lower left: which screen. Top middle: close.', true],
]
export const PickerKeys = () => (
  <div class="lines"><For each={PICKER_KEYS.filter((k) => !k[2] || hasDial())}>{([how, what]) => <div class="line"><div class="says"><div class="name">{how}</div><div class="help">{what}</div></div></div>}</For></div>
)

export function Transition() {
  // The shaders come in only here: they are large.
  const [shaders] = createResource(async () => (await import('../wall-shaders.json')).default as Shaders)
  const effect = () => String(get('wallpaper.effect') ?? '').trim() || 'random'
  const ours = () => familyOf(effect()) === 'Project Night Sky'
  const nameOf = (id: string) => effectName(id, transitionName)
  let canvas: HTMLCanvasElement | undefined
  let playing: Player | undefined
  const [real, setReal] = createSignal(true)
  const play = () => playing?.play(ours() ? effect().slice(NIGHTSKY.length) : 'fade', (get('wallpaper.preset_timing') !== false && STUDIO_MS[effect()]) || get('wallpaper.effect_ms') || ownLength(effect()), originOf(get('wallpaper.origin') ?? 'auto', null))
  createEffect(on(shaders, (s) => {
    if (!s || !canvas || playing) return
    try {
      playing = player(canvas, s)
      setReal(playing.real)
    } catch {
      setReal(false)
    }
  }))
  createEffect(on(() => [effect(), get('wallpaper.effect_ms'), get('wallpaper.origin')], () => queueMicrotask(play), { defer: true }))
  onCleanup(() => playing?.stop())
  return (
    <span class="transition">
      <button class="wall-play" title="Play it" aria-label={`Play the ${nameOf(effect())} transition`} onClick={play}>
        <canvas ref={canvas} width={320} height={200} />
      </button>
      <span class="stacked">
        <Select class="field pick" label="Transition" value={(shaders(), effect())} onChange={(v) => void change('wallpaper.effect', v === 'random' ? null : v)}>
          <option value="random">A new one each time</option>
          <option value={PLAIN_FADE}>{nameOf(PLAIN_FADE)}</option>
          <For each={FAMILIES}>{(f) => <optgroup label={f.name}><For each={f.ids}>{(id) => <option value={id}>{nameOf(id)}</option>}</For></optgroup>}</For>
          <optgroup label="Project Night Sky"><For each={shaders() ? builtOf(shaders()!) : []}>{(t) => <option value={`${NIGHTSKY}${t}`}>{transitionName(t)}</option>}</For></optgroup>
          <Show when={effect() !== 'random' && effect() !== PLAIN_FADE && !familyOf(effect())}><option value={effect()}>{nameOf(effect())}</option></Show>
        </Select>
        <Show when={!ours() || !real()}><span class="quiet-word">It plays on the desktop. A plain fade stands in here.</span></Show>
      </span>
    </span>
  )
}

