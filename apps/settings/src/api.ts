// Calls into the settings app's Rust side, and the live feed from Project Night Sky.
import { invoke } from '@tauri-apps/api/core'
import type { LockModel, LockState } from './lock'
import { listen } from '@tauri-apps/api/event'
import type { Builtin, ModInfo } from './modschema'
import type { WhScan } from './windhawk'

/** An action as written in nightsky.toml: text, or a table with words. */
export type Value = string | { do?: string; turn?: string; left?: string; right?: string; wheel?: string; use?: string; label?: string; icon?: string }

export type Control = {
  control: string
  label: string
  icon: string
  kind: 'action' | 'turn' | 'intent' | 'wheel' | 'none'
  value: Value | null
  builtin: Value | null
  custom: boolean
}
export type WheelEntry = { label: string; icon: string; enabled: boolean; kind: string }
export type ContextModel = {
  key: string
  name: string
  controls: Control[]
  wheel: WheelEntry[]
  wheel_value: Value[] | null
  wheel_custom: boolean
  intents: Record<string, { label: string; icon: string; kind: string; value?: Value | null }>
}
export type AppModel = {
  name: string
  context: string | null
  exe: string[]
  title: string[]
  browser: boolean
  playing_only: boolean
  /** A player that takes Space for play and pause. */
  space_pauses: boolean
  builtin: boolean
  custom: boolean
  intents: string[]
  mine: Record<string, any> | null
  builtin_raw: Record<string, any> | null
}
/** Keys and mouse buttons, and what each does. */
export type Controls = {
  dial: boolean
  keyboard: boolean
  mouse: boolean
  /** The right button over files opens Project Night Sky's menu. */
  hold_menu: boolean
  /** Only holding it does. */
  menu_by_holding: boolean
  /** Your own, laid over `builtin`. */
  mine: Record<string, Value>
  builtin: Record<string, Value>
  /** Per kind of app (`context:video`) or per app (`app:Notes`). */
  scoped: Record<string, Record<string, Value>>
  wheel: { previous: string[]; next: string[]; pick: string[]; back: string[] }
}

/** What makes the look; a null takes a choice back. */
/** A part's own look; unset is the theme's, and light or dark with everything else. */
export type OwnLook = {
  theme: string
  colour?: string | null
  colour_all?: boolean
  layers?: Record<string, string>
  glass?: boolean
  mode?: string | null
  font?: string | null
}

type Drawn = {
  /** What everything is drawn with, by name. */
  values: Record<string, string>
  /** The same of each part that has its own look. */
  own?: Record<string, Record<string, string>>
  /** The look as it is now, for a part to keep. */
  keep?: OwnLook
}

export type LookPatch = {
  theme?: string | null
  glass?: boolean | null
  /** "wallpaper", "cover", "windows" or a colour; unset, the theme's own. */
  colour?: string | null
  colour_all?: boolean | null
  layers?: Record<string, string> | null
  switcher?: string | null
  start?: string | null
  menu?: string | null
  /** "light", "dark", "wallpaper", "sun" or "hours"; unset, as Windows is. */
  mode?: string | null
  font?: string | null
  parts?: Record<string, OwnLook> | null
  sounds?: string | null
}

export type Appearance = Drawn & {
  theme: string
  switcher?: string | null
  start?: string | null
  menu?: string | null
  mode?: string | null
  light_from?: string | null
  dark_from?: string | null
  mode_windows?: boolean
  glass?: boolean
  colour?: string | null
  colour_all?: boolean
  layers?: Record<string, string>
  /** The parts with a look of their own. */
  font?: string | null
  parts?: Record<string, OwnLook>
  pointers?: boolean
  ui_scale?: number | null
  /** The plain look stands in for yours. */
  plain?: boolean
  /** How many looks Undo can go back. */
  undo?: number
  /** It's light now, as Windows, the hour or the wallpaper has it. */
  light?: boolean
}

/** One change, as the history keeps it. */
/** `undo`: false when it can't go back, since a private value isn't kept. */
export type ChangeEntry = { id: number; at: number; what?: string | null; undo?: boolean; items: { path: string[]; from: unknown; to: unknown; private?: boolean }[] }

export type Model = {
  path: string
  error: string | null
  /** The settings named in the file, as `island.dock`. */
  mine?: string[]
  /** What was changed lately, the newest first. */
  changes?: ChangeEntry[]
  /** After a save: which of those it is, when it's one that can go back. */
  change?: number | null
  /** After a save: something that didn't go with it. */
  note?: string
  ignored?: string[]
  contexts: ContextModel[]
  wheels: Record<string, { title: string; items: WheelEntry[]; value: Value[] | null; custom: boolean }>
  apps: AppModel[]
  controls: Controls
  audio?: Record<string, any>
  settings: Record<string, any>
  island: Record<string, any>
  /** `[motion]`: how much Project Night Sky moves ("lively", "windows" or "calm"), Windows' animation
   * effects switch, and how other apps' windows move, read the way the daemon reads them. */
  motion?: MotionModel
  integrations: Record<string, any>
  launch: Launch
  appearance?: Appearance
  sounds?: { pack: string; volume: number }
  exports?: { terminal: boolean; vscode: boolean; windows_theme: boolean }
  /** Project Night Sky's Start, `[start]`: every key, with its default when unset. */
  start?: StartModel
  /** Space previews the file selected in Explorer, `[quick_look]`. */
  quick_look?: { on: boolean }
  /** The dock, `[dock]`: every key as written, with its default when unset. */
  dock?: Partial<DockModel>
  /** `[panels]`: where each of the dock's panels opens, every one with its default when unset. */
  panels?: Record<string, Aim>
  /** `[switcher]`: Project Night Sky's Alt+Tab, every key with its default when unset. */
  switcher?: SwitcherModel
  /** `[glass]`: see-through windows for other apps, every key with its default when unset. */
  glass?: GlassModel
  /** `[wallpaper]`: how wallpapers change, every key with its default when unset. */
  wallpaper?: WallpaperModel
  /** `[[wallpaper_sets]]`: named groups of wallpapers, and how each rotates. */
  wallpaper_sets?: WallSetModel[]
  /** `[wallpaper_video]`: how video wallpapers play. */
  wallpaper_video?: WallVideoModel
  /** `[desk]`: widgets on the desktop, every key with its default when unset. */
  desk?: DeskModel
  /** `[lock]`, Project Night Sky's lock screen, every key with its default. */
  lock?: LockModel
  /** `[wallpaper_sources]`, `[wallpaper_engine]` and `[live]`, every key with its default. */
  wallpaper_sources?: Record<string, any>
  wallpaper_engine?: { show: boolean; rating: 'everyone' | 'questionable' | 'mature'; control_playback: boolean }
  live?: Record<string, any>
}
/** How pictures change, the picker and how they fill the screen. */
export type WallpaperModel = {
  /** The transition: an effect's name, "random" (unset), or "nightsky:<id>" for one of Project Night Sky's own. */
  effect?: string | null
  /** How long a change takes, in ms (0 or unset: each effect its own). */
  effect_ms?: number
  /** The Studio effects, and Project Night Sky's own, keep their own lengths (on unset). */
  preset_timing?: boolean
  /** The picker closes once a picture is chosen (unset: it does). */
  close_after_choosing?: boolean
  /** Win+W holds up the switcher, and letting go of Win chooses. */
  win_w?: boolean
  transition: string | null
  transitions: string[]
  speed: string
  duration: number
  origin: string
  /** The picker's style, or "random": another of `pickers` (none: of all) each time. */
  picker: string | null
  pickers?: string[]
  fit: string | null
  fits: Record<string, string>
  fill: string | null
  screens: string
  battery: boolean
  exact: string
}
/** When a set changes the wallpaper, in what order, and on which screens. */
export type RotationModel = {
  when: 'off' | 'minutes' | 'hourly' | 'daily' | 'sign-in' | 'time-of-day' | 'light-dark'
  minutes: number
  /** Over the minutes when set: 30 or more. */
  seconds?: number
  at: string
  order: 'shuffle' | 'in-order'
  screens: 'alike' | 'each'
  times: { morning: string; day: string; evening: string; night: string }
  period_sets: Record<string, string>
  light_set: string
  dark_set: string
}
/** One `[[wallpaper_sets]]`: its folders, tags and picks, less its excludes. */
export type WallSetModel = { name: string; folders: string[]; subfolders: boolean; tags: string[]; items: string[]; exclude: string[]; rotation: RotationModel }
/** `[desk]`. */
export type DeskModel = {
  on: boolean
  widgets: string[]
  styles: Record<string, string>
  seconds: boolean
  hours: 'auto' | '12' | '24'
  auto_fit: boolean
  legibility: 'auto' | 'plate' | 'plain'
  curtain_at_start: boolean
  idle: boolean
  idle_after: number
}
/** What the desk's widgets are doing, in `status`. */
export type DeskStatus = { on: boolean; curtain: boolean; editing: boolean; fonts: string[]; layer: boolean }
/** `[wallpaper_video]`. */
export type WallVideoModel = { sound: boolean; volume: number; fit: 'fill' | 'fit'; previews: boolean }
/** Which keys open Project Night Sky's Alt+Tab, which windows it lists, what's behind it and the pointer on it. */
export type SwitcherModel = {
  win_tab: boolean
  win_tab_shows: 'overview' | 'switcher'
  sticky: boolean
  same_app: boolean
  /** The key's place, as `KeyboardEvent.code` names it. */
  same_app_key: string
  corner: 'off' | 'top-left' | 'top-right' | 'bottom-left' | 'bottom-right'
  corner_wait_ms: number
  desktops: 'this' | 'all' | 'windows'
  this_screen: boolean
  exclude: string[]
  max_windows: number
  background: 'style' | 'blur' | 'dim' | 'none'
  mouse: boolean
  close: boolean
}
/** One Glass rule: what it leaves out comes from the default rule. */
export type GlassRule = { on?: boolean; backdrop?: string; dark?: string; corners?: string; border?: string; title?: string; extend?: boolean; inside?: boolean }
/** `[glass]`. */
export type GlassModel = { on: boolean; default: GlassRule; apps: Record<string, GlassRule>; skip: string[]; kill_key: string }
/** What Glass is doing, from `nightsky status`. */
export type GlassStatus = {
  on: boolean
  active: boolean
  held_by: string[]
  windows: number
  apps: { app: string; rule: string; windows: number; inside: { state: string; why?: string } | null; restored_as_default: string[] }[]
  inside: { wanted: boolean; held: string | null; dll: { error?: string } | null; kill_key: { keys?: string; error?: string } | null; turned_off: string[] }
  errors: string[]
}
/** When the dock slides away, what its clicks do, its size, and how its icons swell and hop. */
export type DockModel = {
  hide: string
  hide_for: string
  hide_each_screen: boolean
  hide_snapped: boolean
  hide_except: string[]
  task_view_shows: boolean
  hide_wait_ms: number
  asked_hide_ms: number
  middle: string
  ctrl_middle_ends: boolean
  app_volume: boolean
  group: string
  height: number
  icon: number
  cell: number
  magnify: number
  reach: number
  curve: string
  spacing: number
  breathe: boolean
  smoothing: string
  magnify_parts: string
  hop: number
  wallpaper: boolean
}
export type MotionModel = {
  mode: 'lively' | 'windows' | 'calm'
  windows_animates: boolean
  minimize: 'genie' | 'scale' | 'swell' | 'random' | 'off'
  close: 'dissolve' | 'fade' | 'shatter' | 'tv' | 'random' | 'off'
  minimize_ms: number
  close_ms: number
  /** A window changing size: its picture morphs to the new place. */
  morph: 'morph' | 'off'
  morph_ms: number
  /** A window an app opens rises in place (out of its dock icon, opened from the dock). */
  open: 'rise' | 'off'
  open_ms: number
  /** A window Project Night Sky brings to the front arrives. */
  switch: 'arrive' | 'off'
  switch_ms: number
  /** A dissolving window's specks, in pixels. */
  dust: number
  glide: boolean
  /** Pixels at 100%; 0 never snaps. */
  snap: number
  /** Held, these stop a snap: any of "ctrl", "alt" and "shift". */
  snap_keys: string[]
  /** A side dragged near an edge snaps too. */
  snap_resize: boolean
  /** An outline shows where a dragged window will snap. */
  snap_outline: boolean
  /** A thrown window snaps near where it stops. */
  slide_snap: boolean
  /** With Win held, a window moves and sizes from anywhere on it. */
  win_drag: boolean
  /** How quickly a thrown window slows, 2 to 30. */
  slowdown: number
}
/** Where a panel or Start stands along its screen. */
export type Along = 'part' | 'left' | 'centre' | 'right'
export type Aim = { at: Along; shift: number }
/** What the dock's Start opens, the web line, closing when left alone, and which side sections show. */
export type StartModel = {
  button: string
  win_key: boolean
  win_n: boolean
  win_a: boolean
  /** Where Start stands along the screen: "part" (over the dock), "left", "centre" or "right". */
  at: Along
  /** DIPs right of there; less than nothing is left. */
  shift: number
  web_search: boolean
  web_address: string
  /** Files on this PC's drives are found by name. */
  files: boolean
  /** Folders left out of that. */
  files_off: string[]
  close_after_s: number
  lively_on_battery: boolean
  clipboard: boolean
  sections: Record<string, boolean>
}
export type ThemeProblem = { at: string; message: string; fatal: boolean }
export type ThemeEntry = {
  id: string
  name: string
  author?: string
  description?: string
  builtin: boolean
  broken?: boolean
  extends?: string | null
  modes: string[]
  accent?: 'theme' | 'cover' | 'wallpaper'
  json?: string | null
  /** What a small picture of it is drawn with, light or dark as it would be now. */
  values?: Record<string, string>
  /** The same light and dark, for one that has both. */
  both?: { light: Record<string, string>; dark: Record<string, string> } | null
  problems: ThemeProblem[]
  unread: number
}
export type TokenSpec = { name: string; group: string; kind: 'color' | 'number' | 'flag' | 'font' | 'material' | 'form' | 'switch' | 'pointer' | 'motion' | 'atmosphere' | 'centre' | 'digits' | 'palette' | 'walltransition' | 'wallpicker'; label: string }
export type ThemeList = { themes: ThemeEntry[]; tokens: TokenSpec[]; mode: string }
export type ThemeAside = { folder: string; name: string }
export type ThemeReading = { what: string; token: string; ratio: number; least: number; passes: boolean }
export type ThemeCheck = { values: Record<string, string>; readings: ThemeReading[]; problems: ThemeProblem[] }
export type Launcher = { name: string; path: string; art?: string | null }
export type Launch = {
  apps: Launcher[]
  games: Launcher[]
  steam: boolean
  hide: string[]
  wallpapers: string[]
  wallpaper_minutes: number
  /** Over the minutes when set: 30 or more. */
  wallpaper_seconds?: number
}
export type Status = {
  type: 'status'
  connected: boolean
  paused: boolean
  profile: string
  context?: string
  battery: number | null
  focus: { exe: string; title: string; url: string }
  clients: string[]
  autostart: boolean
  version?: string
  uptime_s?: number
  memory_kb?: number | null
  /** Mapped shortcuts that another app has. */
  shortcuts_taken?: string[]
  /** Built-in shortcuts left to the keyboard: on one of your layouts they type a character. */
  shortcuts_typing?: Typing[]
  /** What other apps' windows do now, and what holds an effect off: "Windhawk <mod>" or "calm motion". */
  window_effects?: { minimize: string; close: string; morph?: string; open?: string; switch?: string; glide: boolean; snap: boolean; held_by: string[] } | null
  /** Windhawk's taskbar mods that are on: while any is, the dock holds off and Windows' taskbar is back. */
  dock?: { windhawk: string[] } | null
  /** Windhawk's mods that are on, and which of Project Night Sky's pieces each holds off. */
  windhawk?: { installed: boolean; on: string[]; held: Record<string, string[]>; in_settings?: string[] } | null
  /** What a shape of the island Windhawk's own holds. */
  island?: { windhawk: boolean; held: boolean } | null
  /** Project Night Sky's Alt+Tab: whether Windhawk's Flip 3D mod is on, and so Project Night Sky leaves its keys to it. */
  win_key?: { on: boolean; screen_reader?: boolean } | null
  switcher?: { on: boolean; windhawk: boolean; held_off: boolean; win_tab: boolean; sticky: boolean } | null
  /** Glass on other apps' windows. */
  glass?: GlassStatus | null
  /** The desktop widgets. */
  desk?: DeskStatus | null
  /** The look: being tried, plain, who else switches Windows, and how each app took its colours. */
  look?: { trying_s: number | null; plain: boolean; dark: boolean; wallpaper: string | null; windows_mode: string | null; exports: Record<string, string> } | null
  /** Your own cutouts: each screen's wallpaper and whether it has one. */
  cutout?: CutoutStatus | null
}
/** `status.cutout`. */
export type CutoutStatus = {
  screens: { screen: string; picture: string; name: string; has: boolean }[]
  kept: number
  working: boolean
  last: { what: 'choose' | 'forget'; picture: string; error: string | null } | null
}

/** A key that types a character on one of your keyboard layouts. */
export type Typing = { key?: string; layout: string; text: string }

export const api = {
  startDaemon: () => invoke<void>('start_daemon'),
  obsPasswordSaved: () => invoke<boolean>('obs_password_saved'),
  setObsPassword: (password: string) => invoke<Model>('set_obs_password', { password }),
  keysState: () => invoke<string>('keys_state'),
  keysSet: (on: boolean) => invoke<string>('keys_set', { on }),
  /** Project Night Sky's lock screen as it stands in Windows, and turning it on or off (asks for administrator approval). */
  lockState: () => invoke<LockState>('lock_state'),
  lockSet: (on: boolean) => invoke<{ state: LockState; model: Model }>('lock_set', { on }),
  /** Plays a design (null: the next one) full screen on the desktop. */
  lockTry: (design: string | null) => invoke<void>('lock_try', { design }),
  model: () => invoke<Model>('get_model'),
  /** The page this window was opened at (`--page`), once. */
  wantedPage: () => invoke<string | null>('wanted_page'),
  updateCheck: () => invoke<string | null>('update_check'),
  updateInstall: () => invoke<void>('update_install'),
  diagnostics: () => invoke<string>('diagnostics'),
  steamGames: () => invoke<{ name: string; id: string; hidden: boolean }[]>('steam_games'),
  setControl: (context: string, control: string, value: Value | null, what: string) => invoke<Model>('set_control', { context, control, value, what }),
  setMapping: (scope: string, changes: [string, Value | null][], what: string) => invoke<Model>('set_mapping', { scope, changes, what }),
  shortcutFree: (trigger: string) => invoke<boolean>('shortcut_free', { trigger }),
  shortcutTypes: (trigger: string) => invoke<Typing | null>('shortcut_types', { trigger }),
  audioTool: (what: 'check' | 'repair' | 'test') => invoke<string>('audio_tool', { what }),
  fullVolumeInCalls: () => invoke<boolean>('full_volume_in_calls'),
  setFullVolumeInCalls: (on: boolean) => invoke<void>('set_full_volume_in_calls', { on }),
  setWheel: (which: string, items: Value[] | null, what: string) => invoke<Model>('set_wheel', { which, items, what }),
  setApp: (name: string, changes: Record<string, any>, what: string) => invoke<Model>('set_app', { name, changes, what }),
  addApp: (name: string, exe: string, context: string, spacePauses: boolean, what: string) => invoke<Model>('add_app', { name, exe, context, spacePauses, what }),
  addSite: (title: string, context: string, what: string) => invoke<Model>('add_site', { title, context, what }),
  removeApp: (name: string, what: string) => invoke<Model>('remove_app', { name, what }),
  setValue: (path: string[], value: unknown) => invoke<Model>('set_value', { path, value }),
  /** Several settings as one change, with a name for the history. */
  setValues: (changes: [string[], unknown][], what: string) => invoke<Model>('set_values', { changes, what }),
  undoChange: (id: number) => invoke<Model>('undo_change', { id }),
  /** Every setting as it is when nothing's chosen. */
  usualSettings: () => invoke<Record<string, any>>('usual_settings'),
  /** Windows has met a Project Night Sky dial at some time. */
  dialKnown: () => invoke<boolean>('dial_known'),
  /** Every mod in the mods folder, checked as Project Night Sky checks it. */
  modsList: () => invoke<ModInfo[]>('mods_list'),
  setModOn: (id: string, on: boolean, granted: string[], what: string) => invoke<Model>('set_mod_on', { id, on, granted, what }),
  /** Saves one of a mod's settings once it fits; null resets it. Says how it was changed to fit, if it was. */
  setModValue: (id: string, key: string, value: unknown, what: string) => invoke<string | null>('set_mod_value', { id, key, value, what }),
  /** Project Night Sky's own features on the Mods page. */
  modsBuiltins: () => invoke<Builtin[]>('mods_builtins'),
  setBuiltin: (id: string, on: boolean, what: string) => invoke<Model>('set_builtin', { id, on, what }),
  /** Brings in a mod from a .zip or a folder, checked first; `exists:<name>` when one is there. */
  importMod: (path: string, replace: boolean) => invoke<{ id: string; name: string; replaced: boolean }>('import_mod', { path, replace }),
  /** Takes a mod out: its folder and what it stored to the recycle bin, its settings with them. */
  removeMod: (id: string, what: string) => invoke<Model>('remove_mod', { id, what }),
  /** Windhawk's mods, each setting with what it becomes in Project Night Sky (only read). */
  windhawkScan: () => invoke<WhScan>('windhawk_scan'),
  /** Brings over the rows ticked (`<mod>/<row>`) and keeps the record. */
  windhawkImport: (picks: string[]) => invoke<Model>('windhawk_import', { picks }),
  describe: (text: string, turn: boolean) => invoke<string>('describe', { text, turn }),
  windows: () => invoke<{ exe: string; title: string }[]>('windows'),
  installedApps: () => invoke<Launcher[]>('installed_apps'),
  pickPath: (folder: boolean) => invoke<string | null>('pick_path', { folder }),
  ipc: (message: Record<string, unknown>) => invoke<any>('ipc', { message }),
  /** The next wallpaper, or the picker on the desktop: all this window may ask to be done there. */
  wallpaperGo: (to: 'next' | 'pick') => invoke<void>('wallpaper_go', { to }),
  exportSettings: () => invoke<string | null>('export_settings'),
  importPreview: (text: string) => invoke<string[]>('import_preview', { text }),
  importSettings: (text: string) => invoke<Model>('import_settings', { text }),
  resetAll: () => invoke<Model>('reset_all'),
  restoreSettings: () => invoke<Model>('restore_settings'),
  configStamp: () => invoke<number>('config_stamp'),
  open: (what: string) => invoke<void>('open', { what }),
  nightskyPath: () => invoke<string>('nightsky_path'),
  themeList: () => invoke<ThemeList>('theme_list'),
  themeCheck: (id: string, json: string, mode?: string) => invoke<ThemeCheck>('theme_check', { id, json, mode }),
  themeFix: (id: string, json: string, mode?: string) => invoke<Record<string, string>>('theme_fix', { id, json, mode }),
  themeSimple: (choices: Record<string, string>) => invoke<Record<string, string>>('theme_simple', { choices }),
  themeSave: (id: string, json: string) => invoke<ThemeList>('theme_save', { id, json }),
  themeCreate: (from: string, name: string) => invoke<string>('theme_create', { from, name }),
  themeRemove: (id: string) => invoke<ThemeList & { set_aside?: string | null }>('theme_remove', { id }),
  themeAside: () => invoke<ThemeAside[]>('theme_aside'),
  themeRestore: (folder: string) => invoke<string>('theme_restore', { folder }),
  themeHistory: (id: string) => invoke<{ version: string; json: string }[]>('theme_history', { id }),
  themeExport: (id: string) => invoke<string | null>('theme_export', { id }),
  lookKeep: (patch: LookPatch, what: string) => invoke<Model>('look_keep', { patch, what }),
  lookUndo: () => invoke<Model>('look_undo'),
  vibeSave: () => invoke<string | null>('vibe_save'),
  vibeOpen: (text: string) => invoke<{ name: string; patch: LookPatch }>('vibe_open', { text }),
  themeImport: (text: string) => invoke<string>('theme_import', { text }),
  themePrompt: (mood: string) => invoke<string>('theme_prompt', { mood }),
  /** A wallpaper preview picture as a data URL. */
  wallPreview: (path: string) => invoke<string>('wall_preview', { path }),
  /** Asks the background app's wallpaper sources; every request is answered. */
  lock: async (request: Record<string, unknown>) => ((await invoke<any>('ipc', { message: { op: 'lock', ...request } })) ?? {}).answer ?? {},
  /** The right-click menu's pictures, and the menu itself to try. */
  menu: async (request: Record<string, unknown>) => ((await invoke<any>('ipc', { message: { op: 'menu', ...request } })) ?? {}).answer ?? {},
  /** What's on the desktop, and everything done to it. */
  widgets: async (request: Record<string, unknown>) => ((await invoke<any>('ipc', { message: { op: 'widgets', ...request } })) ?? {}).answer ?? {},
  /** The editor's side panel: where it stands, in pixels, and whether it shows. */
  widgetsPlace: (at: [number, number, number, number], shown: boolean) => invoke<void>('widgets_place', { at, shown }),
  wallpaper: async (request: Record<string, unknown>) => ((await invoke<any>('ipc', { message: { op: 'wallpaper', ...request } })) ?? {}).answer ?? {},
}

let leaveGuard: (() => Promise<boolean>) | null = null
let leaving: Promise<boolean> | null = null

/** What has to agree before the window moves on, such as unsaved work. Returns its removal. */
export function guardLeaving(guard: () => Promise<boolean>) {
  leaveGuard = guard
  return () => {
    if (leaveGuard === guard) leaveGuard = null
  }
}

/** Asks whatever is guarding the page, once however many things try to leave. */
export function mayLeave() {
  if (!leaveGuard) return Promise.resolve(true)
  leaving ??= leaveGuard().finally(() => { leaving = null })
  return leaving
}

export function onNightSky(handler: (message: any) => void) {
  return listen<any>('nightsky', (event) => handler(event.payload))
}

/** Project Night Sky's Start asked for a page while this window was already open. */
export function onPage(handler: (route: string) => void) {
  return listen<string>('page', (event) => handler(event.payload))
}
