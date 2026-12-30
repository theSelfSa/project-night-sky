// Development only: runs the UI in a plain browser with a stand-in for the
// Rust side, fed by the built-in mapping (see the preview_model test).
import { emit } from '@tauri-apps/api/event'
import { mockIPC, mockWindows } from '@tauri-apps/api/mocks'
import { seen } from './lookrules'

// ?window=widgets is the widget editor's side panel.
// ?theme=washi&light=1&dial=0&large=1&trouble=1&off=1&page=dock&welcome=1 look at it another way.
const asked = new URLSearchParams(location.search)
const has = (key: string) => asked.get(key) === '1'

const read = (file: string, otherwise: unknown) => fetch(`/preview/${file}.json`).then((r) => r.json()).catch(() => otherwise)
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)
const at = (from: any, path: string[]) => path.reduce((o, k) => (o == null ? undefined : o[k]), from)
const put = (into: any, path: string[], value: unknown) => {
  let o = into
  for (const key of path.slice(0, -1)) o = o[key] ??= {}
  o[path[path.length - 1]] = value
}

/** A made-up wallpaper, drawn: its sky, its sun and its hills. */
const PICTURES: [string, string[], string][] = [
  ['Ember valley', ['#2A1530', '#8C3D4F', '#F0A35E'], '#35192F'],
  ['Lagoon', ['#0B2B3A', '#1F6B78', '#A9D8C9'], '#0F3841'],
  ['First snow', ['#D9E4EC', '#B9CBD8', '#F1E9DC'], '#5F7A8C'],
  ['Fireflies', ['#101418', '#1F3B2E', '#6FA55B'], '#163126'],
  ['Neon coast', ['#20124D', '#6A3FA0', '#F08BB4'], '#2A1857'],
  ['Red mesa', ['#3A1D12', '#A4532B', '#F2C27C'], '#4C2413'],
]
const drawn = (path: string) => {
  const [, sky, hill] = PICTURES.find((p) => path.includes(p[0])) ?? PICTURES[0]
  return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 400" preserveAspectRatio="xMidYMid slice"><defs><linearGradient id="g" x2="0" y2="1"><stop stop-color="${sky[0]}"/><stop offset=".55" stop-color="${sky[1]}"/><stop offset="1" stop-color="${sky[2]}"/></linearGradient></defs><path fill="url(#g)" d="M0 0h640v400H0z"/><circle cx="430" cy="150" r="42" fill="#fff" opacity=".8"/><path d="M0 268 90 214l58 36 88-86 70 64 66-34 92 70 78-40 98 54v172H0z" fill="${hill}" opacity=".8"/><path d="M0 330l120-34 110 28 130-40 120 38 160-30v112H0z" fill="${hill}"/></svg>`)}`
}

/** Widgets come from a real desk run for this page, if there is one. */
const desk = (message: unknown) => fetch('/desk', { method: 'POST', body: JSON.stringify(message) }).then((r) => r.json())
function followDesk() {
  let was = ''
  const look = async () => {
    const list = await desk({ do: 'list' }).catch(() => null)
    const now = JSON.stringify(list)
    if (list && now !== was) void emit('nightsky', { type: 'widgets', list })
    was = now
    setTimeout(look, list ? 120 : 5000)
  }
  void look()
}

export async function install() {
  // To walk through the pages from the browser's console.
  Object.assign(window, { goTo: (to: string) => import('./go').then((g) => g.go(to)) })
  const [model, usual, mods, builtins, windhawk, themes] = await Promise.all([
    read('model', {}), read('usual', {}),
    // The two example mods and the built-in rows, as Rust lists them (the preview_mods test).
    read('mods', []), read('builtins', []),
    // The Windhawk import sheet from made-up mods (the preview_windhawk test); none when it isn't there.
    read('windhawk', { installed: false }),
    read('themes', { themes: [], tokens: [], mode: 'dark' }),
  ])
  /** A look as Rust would draw it: its theme, light or dark, its colours and font. The wallpaper is a dark green one. */
  const drawn = (look: any) => {
    const t = themes.themes.find((t: any) => t.id === (look.theme || 'graphite'))
    const windows = has('light') ? 'light' : 'dark'
    const mode = ['light', 'dark'].includes(look.mode) ? look.mode : look.mode === 'wallpaper' ? 'dark' : t?.modes.length === 1 ? t.modes[0] : windows
    const values = { ...(t?.[look.colour === 'wallpaper' && look.colour_all ? 'wall' : 'in'][mode] ?? model.appearance.values), ...(look.font ? { 'font-ui': look.font, 'font-display': look.font } : {}) }
    const one = look.colour?.startsWith('#') ? look.colour : look.colour === 'wallpaper' ? t?.wall[mode].signal : look.colour === 'windows' ? '#2F6FD8' : null
    const see = seen(look)
    if (see !== null) values['see-through'] = String(see)
    return { mode, values: one ? { ...values, signal: one, accent: one } : values }
  }
  // Made-up states: one mod running, one stopped by its errors.
  const modStatus = [
    { id: 'focus-chime', state: 'running', error: null as string | null, errors: 0, listens: ['focus', 'command', 'settings'] },
    { id: 'app-tint', state: has('trouble') ? 'stopped' : 'running', error: has('trouble') ? 'app-tint/main.luau:31: nightsky.overlay.new: window 4242 has closed' : null, errors: 5 },
  ]
  // It's made from the built-in mapping, so none of that is anyone's own.
  model.controls.mine = {}
  model.changes = []
  model.mine = []
  model.appearance.solid = has('solid')
  model.appearance.theme = asked.get('theme') ?? 'graphite'
  /** Each part's own look, as Rust would draw it: its theme, light or dark. */
  const drawOwn = () => {
    const a = model.appearance
    const now = drawn(a)
    a.values = now.values
    a.own = Object.fromEntries(Object.entries(a.parts ?? {}).map(([part, own]: [string, any]) => [part, drawn({ ...own, mode: own.mode || now.mode }).values]))
    a.keep = { theme: a.theme, colour: a.colour === 'wallpaper' ? '#4F7F5B' : a.colour ?? null, colour_all: !!a.colour_all, layers: a.layers ?? {}, glass: a.glass ?? null, mode: now.mode, font: a.font ?? null }
  }
  // As someone matching the wallpaper has it, with one part kept apart.
  if (has('match')) Object.assign(model.appearance, { colour: 'wallpaper', colour_all: true, mode: 'wallpaper' })
  drawOwn()
  if (has('own')) {
    model.appearance.parts = { menu: { ...model.appearance.keep, theme: 'washi', mode: 'light' }, dock: { ...model.appearance.keep, colour: '#3E8E41' } }
    drawOwn()
  }
  if (has('welcome')) localStorage.removeItem('nightsky.welcomed')
  if (has('large')) document.documentElement.toggleAttribute('data-large', true)
  const dial = asked.get('dial') !== '0'
  if (!dial) model.controls.dial = false
  const status = {
    type: 'status', connected: dial, paused: false, profile: 'YouTube', context: 'Video', battery: dial ? 82 : null,
    focus: { exe: 'zen.exe', title: 'YouTube', url: '' }, clients: ['settings'], autostart: true, version: '1.0.0', memory_kb: 4500,
    shortcuts_taken: has('trouble') ? ['ctrl+alt+j'] : [], shortcuts_typing: [],
    // Stands in for Windhawk's mods holding pieces off.
    windhawk: has('trouble') ? { installed: true, on: ['alt-tab-flip-3d'], held: { switcher: ['alt-tab-flip-3d'] } } : { installed: false, on: [], held: {} },
    window_effects: { minimize: 'on', close: 'on', glide: true, snap: true, get held_by() { return model.motion?.mode === 'calm' ? ['calm motion'] : [] } },
    desk: { on: true, widgets: ['clock'], editing: false },
    look: { trying_s: null, plain: false, dark: true, wallpaper: null, windows_mode: null, exports: {} },
  }
  let id = 0
  const PRIVATE = ['integrations.calendar.url']
  /** Saves for real here, with its line in the history, as the Rust side would. */
  const save = (changes: [string[], unknown][], what?: string | null) => {
    const items = changes.map(([path, value]) => {
      const from = structuredClone(at(model, path))
      put(model, path, value === null ? structuredClone(at(usual, path) ?? null) : value)
      const key = path.join('.')
      model.mine = [...model.mine.filter((k: string) => k !== key), ...(value === null || same(value, at(usual, path)) ? [] : [key])]
      return PRIVATE.includes(key) ? { path, from: null, to: null, private: true } : { path, from, to: value }
    })
    const undo = items.some((i) => !i.private)
    model.changes = [{ id: ++id, at: Date.now() / 1000, what, undo, items }, ...model.changes]
    return { ...structuredClone(model), change: undo ? id : null }
  }
  /** A change made some other way: in the list, under its own words. */
  const kept = (what: string, items: any[] = [{ path: ['controls', 'map'], from: null, to: null }]) => {
    model.changes = [{ id: ++id, at: Date.now() / 1000, what, undo: true, items }, ...model.changes]
    return { ...structuredClone(model), change: id }
  }
  const now = Date.now() / 1000
  const history = PICTURES.map(([name], i) => ({ key: `C:\\Pictures\\${name}.jpg`, name, set: 'Everything', at: now - i * 3600, picture: `C:\\Pictures\\${name}.jpg` }))
  const wallpaper = (m: any) => {
    if (m.do === 'history') return { cursor: 0, list: history }
    if (m.do === 'hidden') return { list: [] }
    if (m.do === 'sets') return { active: 'Everything', ticked: 12, sets: [{ name: 'Everything', everything: true, count: 148, kinds: { still: 131, video: 17 }, sample: history.map((h) => h.picture), picks: [] }] }
    if (m.do === 'status') return { credit: null, pictures: 0, engine: { installed: true, running: true, screens: [], shown: true }, lively: { installed: false }, live: null }
    if (m.do === 'engine_library') return { items: PICTURES.slice(1, 5).map(([title], i) => ({ id: String(i), title, preview: `${title}.jpg`, props: [] })) }
    if (m.do === 'go' || m.do === 'back') history.unshift(...history.splice(history.findIndex((h) => h.key === m.key), 1))
    return { ok: true }
  }
  if (has('changed')) {
    save([[['dock', 'height'], 60]], null)
    save([[['appearance', 'theme'], model.appearance.theme]], 'Theme: Graphite')
    save([[['lock', 'designs'], 'picks'], [['lock', 'picks'], ['neon', 'dial']]], 'Lock screen: Neon')
  }
  mockWindows(asked.get('window') ?? 'main')
  followDesk()
  mockIPC((cmd, args: any) => {
    if (has('off') && ['ipc', 'start_daemon', 'wallpaper_go'].includes(cmd)) throw 'Project Night Sky is not running'
    // Every save refused, as for a file that's open elsewhere.
    if (has('refused') && /^(set|add|remove|look_keep)/.test(cmd)) throw "The settings file can't be written: it's in use"
    switch (cmd) {
      case 'set_value':
        return save([[args.path, args.value]], '')
      case 'set_values':
        return save(args.changes, args.what)
      case 'undo_change': {
        const c = model.changes.find((x: any) => x.id === args.id)
        const m = save(c.items.map((i: any) => [i.path, i.from ?? null]), c.what)
        model.changes = model.changes.slice(1).filter((x: any) => x !== c)
        drawOwn()
        return { ...m, appearance: structuredClone(model.appearance), change: null, changes: structuredClone(model.changes) }
      }
      case 'usual_settings':
        return structuredClone(usual)
      case 'dial_known':
        return dial
      case 'keys_state':
        return 'off'
      case 'config_stamp':
        return 1
      case 'wanted_page':
        return asked.get('page')
      case 'wall_preview':
        return drawn(args.path)
      case 'set_mapping': {
        const scoped = args.scope ? (model.controls.scoped[args.scope] ??= {}) : model.controls.mine
        for (const [trigger, value] of args.changes) {
          if (value === null) delete scoped[trigger]
          else scoped[trigger] = value
        }
        return kept(args.what)
      }
      // Stands in for a shortcut another app has.
      case 'audio_tool':
        return 'Headphones (Buds): refuses sound (device 48000 Hz, mixer 44100 Hz, volume 30%)\n  The mixer\'s rate is out of date. nightsky audio repair fixes it'
      case 'full_volume_in_calls':
        return false
      case 'shortcut_free':
        return args.trigger !== 'ctrl+alt+j'
      case 'add_app':
        model.apps.unshift({ name: args.name, context: args.context, exe: [args.exe], title: [], browser: false, playing_only: false, space_pauses: args.spacePauses, builtin: false, custom: true, intents: [], mine: { name: args.name }, builtin_raw: null })
        return structuredClone(model)
      case 'add_site':
        if (model.apps.some((a: any) => a.name.toLowerCase() === String(args.title).trim().toLowerCase())) throw `Project Night Sky already knows ${String(args.title).trim()}`
        model.apps.unshift({ name: args.title.trim(), context: args.context, exe: [], title: [args.title.trim()], browser: true, playing_only: ['video', 'music'].includes(args.context), space_pauses: false, builtin: false, custom: true, intents: [], mine: { name: args.title.trim() }, builtin_raw: null })
        return structuredClone(model)
      case 'set_app': {
        const app = model.apps.find((a: any) => a.name === args.name)
        if (app && 'space_pauses' in args.changes) {
          app.space_pauses = args.changes.space_pauses ?? app.builtin_raw?.space_pauses ?? false
          app.custom = true
        }
        return kept(args.what)
      }
      case 'set_control': case 'set_wheel': case 'remove_app':
        return kept(args.what)
      case 'get_model':
      case 'import_settings': case 'reset_all':
        return structuredClone(model)
      case 'describe':
        return String(args.text)
      case 'theme_list':
        return structuredClone({ ...themes, themes: themes.themes.map(({ in: both, ...t }: any) => ({ ...t, values: both?.[has('light') && t.modes.includes('light') || !t.modes.includes('dark') ? 'light' : 'dark'] })) })
      // A look is drawn by Rust; here the window keeps its colours, and only the choices move.
      case 'look_keep': {
        const { sounds, ...look } = args.patch
        const items = Object.entries(args.patch).map(([key, to]) => ({ path: ['appearance', key], from: structuredClone(model.appearance[key] ?? null), to }))
        Object.assign(model.appearance, look, { undo: (model.appearance.undo ?? 0) + 1 })
        if (sounds !== undefined) model.sounds.pack = sounds ?? ''
        drawOwn()
        return kept(args.what, items)
      }
      case 'look_undo':
        model.appearance.undo = Math.max(0, (model.appearance.undo ?? 0) - 1)
        return structuredClone(model)
      case 'vibe_open':
        return { name: 'Evening', patch: { theme: 'washi', colour: 'wallpaper', colour_all: true, layers: { motion: 'bridge' }, sounds: 'wood' } }
      case 'vibe_save':
        return 'C:\\Users\\you\\Documents\\My vibe.nightsky-vibe'
      case 'theme_aside':
        return [{ folder: 'old', name: 'An old theme' }]
      case 'theme_create':
        return args.from
      case 'theme_history':
        return []
      case 'nightsky_path':
        return 'C:/Users/you/AppData/Local/Project Night Sky/nightsky.exe'
      case 'windows':
        return [{ exe: 'Photoshop.exe', title: 'Adobe Photoshop' }, { exe: 'Spotify.exe', title: 'Spotify' }]
      case 'mods_list':
        return structuredClone(mods)
      case 'mods_builtins':
        return structuredClone(builtins)
      case 'set_builtin': {
        const b = builtins.find((x: any) => x.id === args.id)
        if (b) b.on = args.on
        return structuredClone(model)
      }
      case 'set_mod_on': {
        const m = mods.find((x: any) => x.id === args.id)
        if (m) {
          m.on = args.on
          m.granted = args.granted
          for (const p of m.permissions ?? []) p.granted = args.granted.includes(p.name)
        }
        return structuredClone(model)
      }
      case 'set_mod_value':
        return null
      case 'windhawk_scan':
        return structuredClone(windhawk)
      case 'windhawk_import':
        windhawk.record = { at: Date.now() / 1000, written: args.picks.length, mods: [...new Set(args.picks.map((p: string) => p.split('/')[0]))] }
        return structuredClone(model)
      case 'import_mod':
        throw "that zip has ../evil.luau, which isn't a path inside the mod's folder"
      case 'ipc':
        // Made up: Windhawk's windows-animations on, holding Window motion off.
        if (args.message.op === 'mods_status') return { type: 'mods_status', mods: modStatus, windhawk: { held: windhawk.held ?? {} } }
        if (args.message.op === 'mod_restart') {
          const m = modStatus.find((x) => x.id === args.message.id)
          if (m) Object.assign(m, { state: 'running', error: null, errors: 0 })
          return null
        }
        if (args.message.op === 'usage' || args.message.op === 'usage_clear') {
          const top = args.message.op === 'usage_clear' ? [] : [
            { what: 'Work · Claude | turn: Volume', count: 412 },
            { what: 'Browser | function: Tabs', count: 96 },
            { what: 'Video · YouTube | key: Play / pause', count: 71 },
          ]
          return { type: 'usage', on: model.settings?.count_use ?? true, days: 12, since: '2026-11-09', top }
        }
        if (args.message.op === 'widgets') return desk(args.message).then((answer) => ({ type: 'widgets', answer }))
        if (args.message.op === 'wallpaper') return { type: 'wallpaper', answer: wallpaper(args.message) }
        if (args.message.op === 'desktops') return { type: 'desktops', current: 0, full: true, list: [{ id: 'a', name: 'Work', named: true, windows: 5, apps: ['Code', 'Terminal'] }, { id: 'b', name: 'Desktop 2', named: false, windows: 1, apps: ['Zen'] }] }
        // The styles as the menu draws them (the preview_menu test in island/menu/picture.rs); drawings where there are none.
        if (args.message.op === 'menu') {
          const own = model.appearance.parts?.menu
          const theme = own?.theme ?? model.appearance.theme
          if (args.message.do !== 'pictures') return { type: 'menu', answer: { ok: true } }
          return read(`menu-${theme}-${own?.mode ?? (has('light') ? 'light' : 'dark')}`, null).then((pictures: any) => ({ type: 'menu', answer: pictures ? { ok: true, pictures } : { ok: false } }))
        }
        if (args.message.op === 'lock') return { type: 'lock', answer: { ok: true, on: !!model.lock?.on, installed: false, design: model.lock?.designs === 'picks' ? (model.lock.picks?.at(-1) ?? 'dial') : 'dial', theme_design: 'dial', picture_mode: true, trouble: null } }
        return args.message.op === 'status' ? status : null
      case 'lock_state':
        return model.lock?.on ? 'on' : 'off'
      case 'lock_set':
        model.lock = { ...model.lock, on: args.on }
        return { state: args.on ? 'on' : 'off', model: structuredClone(model) }

      case 'export_settings':
        return 'C:\\Users\\you\\Documents\\Project Night Sky settings.toml'
      case 'plugin:window|outer_position':
        return { x: 0, y: 0 }
      default:
        return null
    }
  }, { shouldMockEvents: true })
}
