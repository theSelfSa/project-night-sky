// Names, icons and the catalogue of things a control can do. Icons are glyphs
// of Windows' own icon font, the same ones the island draws.
import type { Value } from './api'

export const CONTROL_NAMES: Record<string, string> = {
  top_left: 'Top left',
  top_middle: 'Top middle',
  top_right: 'Top right',
  side_left_upper: 'Side · left upper',
  side_left_lower: 'Side · left lower',
  side_right_upper: 'Side · right upper',
  side_right_lower: 'Side · right lower',
  knob_turn: 'Turn the knob',
  knob_press_turn: 'Press and turn',
  knob_click: 'Click the knob',
}

/** Alt+Tab's styles, any of which works with any theme. */
export const SWITCHER_STYLES = ['flip', 'cascade', 'riffle', 'fan', 'tunnel', 'reactor', 'rider', 'dive', 'sortie', 'magazine', 'bulkhead', 'drum', 'ink', 'rail', 'spread']
/** Start's styles, as [appearance] start names them (nightsky-theme's catalog.rs). */
export const START_STYLES: [string, string][] = [['deck', 'Flight Deck'], ['schematic', 'Schematic'], ['armour', 'Armour Bay'], ['tribunal', 'Tribunal'], ['skyline', 'Skyline'], ['dive', 'Dive'], ['orbit', 'Orbit'], ['visor', 'Visor'], ['hive', 'Hive'], ['console', 'Console'], ['folding', 'Folding Screen']]
/** The right-click menu's styles, as themes and [appearance] name them (nightsky-theme's wall.rs). */
export const MENU_FORMS: { id: string; name: string; what: string }[] = [
  { id: 'blades', name: 'Blades', what: 'Slanted steel plates' },
  { id: 'ink', name: 'Ink', what: 'Torn paper and a brush stroke' },
  { id: 'wings', name: 'Wings', what: 'Armour with sharp fins' },
  { id: 'trails', name: 'Light trails', what: 'Round pods on streaks of light' },
  { id: 'field', name: 'Hexagons', what: 'Cells on rods' },
  { id: 'reactor', name: 'Reactor', what: 'Blocks round a lit core' },
  { id: 'scope', name: 'Gunsight', what: 'One dark dial with fine marks' },
  { id: 'console', name: 'Console', what: 'Flat blocks of colour' },
]
/** The away clock's styles, as themes and [desk.styles] name them (nightsky-theme's desk.rs). */
export const CLOCK_STYLES: { id: string; name: string }[] = [
  { id: 'classic', name: 'Classic' },
  { id: 'bold', name: 'Bold' },
  { id: 'poster', name: 'Poster' },
  { id: 'stack', name: 'Stack' },
  { id: 'script', name: 'Script' },
  { id: 'tech', name: 'Tech' },
]
/** The wallpaper switcher's transitions and picker styles, as themes and [wallpaper] name them (nightsky-theme's wall.rs). */
export const WALL_TRANSITIONS = ['fade', 'dip', 'soft-wipe', 'iris', 'form-iris', 'clock-sweep', 'blinds', 'checker-wave', 'develop', 'noise-dissolve', 'halftone', 'dither', 'hive', 'blast-doors', 'aperture', 'ink-bleed', 'brush', 'hanko', 'glitch-tear', 'pixelate', 'crt', 'cube', 'slash', 'push', 'zoom-through', 'rebuild', 'impact-frames', 'dust', 'burn', 'hyperspace', 'gravity-lens', 'datamosh', 'ripple', 'freeze', 'whip-pan', 'warp', 'breathe', 'speed-lines']
export const WALL_PICKERS = ['strip', 'slant', 'fan', 'cards', 'deck', 'coverflow', 'flow', 'hexagons', 'orbit', 'fisheye', 'tunnel', 'radial-fan']
export const styleName = (m: string) => (m === 'flip' ? 'Flip 3D' : m[0].toUpperCase() + m.slice(1))

export const CONTEXT_ICONS: Record<string, string> = { video: 'theater', music: 'music', browser: 'search', work: 'layout', game: 'game' }
export const CONTEXT_HINTS: Record<string, string> = {
  video: 'YouTube, Netflix, PotPlayer, VLC… any video playing in front',
  music: 'Venuta, Spotify, Apple Music, YouTube Music… any music in front',
  browser: 'Any web page that is not playing',
  work: 'Everything else: editors, design tools, files',
  game: 'Full-screen games: nothing types into the game',
}

/** A wheel ring holds this many items; past it, the rest wait behind More.
 * The same as RING_MAX in crates/nightsky-engine/src/engine.rs. */
export const RING_MAX = 9
/** A longer wheel keeps this many on its ring (RING_ITEMS in engine.rs). */
export const RING_ITEMS = 8

export const isTurn = (control: string) => control === 'knob_turn' || control === 'knob_press_turn'

const GLYPHS: Record<string, number> = {
  volume: 0xe767, mute: 0xe74f, play: 0xe768, pause: 0xe769, previous: 0xe892, next: 0xe893, rewind: 0xeb9e, forward: 0xeb9d,
  scrub: 0xe916, fullscreen: 0xe740, heart: 0xeb51, captions: 0xe7f0, speed: 0xec4a, audio: 0xe8d6, skip: 0xe893, pip: 0xe8a7,
  restart: 0xe72c, theater: 0xe8b2, shuffle: 0xe8b1, repeat: 0xe8ee, lyrics: 0xec4f, music: 0xec4f, queue: 0xe8fd, add: 0xe710,
  open: 0xe8a7, scroll: 0xe8cb, previous_tab: 0xe76b, next_tab: 0xe76c, search: 0xe721, find: 0xe721, back: 0xe72b,
  forward_page: 0xe72a, restore: 0xe7a7, close: 0xe711, zoom: 0xe71e, star: 0xe734, history: 0xe81c, download: 0xe896,
  undo: 0xe7a7, redo: 0xe7a6, copy: 0xe8c8, paste: 0xe77f, clipboard: 0xe77f, save: 0xe74e, terminal: 0xe756, run: 0xe768,
  branch: 0xe943, layout: 0xe80a, component: 0xe8a9, fit: 0xe9a6, folder: 0xe8b7, info: 0xe946, mic: 0xe720, mic_off: 0xec54,
  camera: 0xe722, screenshot: 0xe722, record: 0xe7c8, game: 0xe7fc, chart: 0xe9d9, taskview: 0xe7c4, desktops: 0xe8ab,
  brightness: 0xe706, timer: 0xe916, power: 0xe7e8, lock: 0xe72e, sleep: 0xe708, signout: 0xe77b, bluetooth: 0xe702,
  battery: 0xeba7, keyboard: 0xe765, notification: 0xea8f, dial: 0xe7ad, check: 0xe73e, settings: 0xe713, apps: 0xe71d,
  wheel: 0xeb05, home: 0xe80f, edit: 0xe70f, link: 0xe71b, type: 0xe8d2, code: 0xe943, light: 0xe781, island: 0xe7f4,
  reset: 0xe777, chevron: 0xe76c, plus: 0xe710, globe: 0xe774, window: 0xe737, minimize: 0xe921, x: 0xe8bb, arrowdown: 0xe70d,
  more: 0xe712, switch: 0xe8ab, wallpaper: 0xe91b, speaker: 0xe7f5, awake: 0xec32, headphones: 0xe7f6, compact: 0xe73f, reader: 0xe736, steam: 0xe7fc,
  locate: 0xe81d, open_file: 0xe8e5, sidebar: 0xe700, format: 0xe8d2, warning: 0xe7ba, chat: 0xe8bd, stop: 0xe71a, new_folder: 0xe8f4,
  rename: 0xe8ac, up: 0xe74a, split: 0xe89f, refresh: 0xe72c, show_desktop: 0xe7f4, tools: 0xe90f, dock: 0xe90e, size: 0xe740, move: 0xe7c2,
  palette: 0xe790, maximize: 0xe922, calculator: 0xe8ef, pointer: 0xe7c9, bin: 0xe74d, space: 0xe75d, enter: 0xe751, backspace: 0xe750,
}
export const glyph = (name: string) => String.fromCodePoint(GLYPHS[name] ?? 0xe915)

/** One thing a control can do, ready to pick. */
export type Choice = { group: string; label: string; icon: string; value: Value; turn?: boolean; hint?: string; ask?: 'shortcut' | 'program' | 'text' | 'command' | 'script' }

export const CHOICES: Choice[] = [
  // What this kind of app means by it (the built-in grammar).
  { group: 'Meaning', label: 'Previous', icon: 'previous', value: '@previous', hint: 'track, video or tab' },
  { group: 'Meaning', label: 'Next', icon: 'next', value: '@next', hint: 'track, video or tab' },
  { group: 'Meaning', label: 'Main action', icon: 'star', value: '@main', hint: 'full screen, like, search…' },
  { group: 'Meaning', label: 'Back', icon: 'rewind', value: '@back', hint: '10 s, page, undo' },
  { group: 'Meaning', label: 'Forward', icon: 'forward', value: '@forward', hint: '10 s, page, redo' },
  { group: 'Meaning', label: 'System wheel', icon: 'wheel', value: 'wheel:system' },
  { group: 'Rings', label: 'Switch windows', icon: 'switch', value: { do: 'switch', label: 'Switch', icon: 'switch' }, hint: 'your Alt+Tab, turned by the knob' },
  { group: 'Rings', label: 'Apps', icon: 'apps', value: { do: 'list:apps', label: 'Apps', icon: 'apps' }, hint: 'set under Apps > Launch' },
  { group: 'Rings', label: 'Type', icon: 'keyboard', value: { do: 'type', label: 'Type', icon: 'keyboard' }, hint: 'keys type words; turn picks, Space puts in, hold Space for Enter' },
  { group: 'Rings', label: 'Window layout', icon: 'layout', value: { do: 'list:layouts', label: 'Layout', icon: 'layout' }, hint: 'turn to try layouts on the window in front' },
  { group: 'Rings', label: 'Games', icon: 'game', value: { do: 'list:games', label: 'Games', icon: 'game' } },
  { group: 'Project Night Sky', label: 'Next wallpaper', icon: 'next', value: { do: 'wallpaper:next', label: 'Next wallpaper', icon: 'wallpaper' }, hint: 'changes at once, as a tap of Win+W does' },
  { group: 'Project Night Sky', label: 'Previous wallpaper', icon: 'previous', value: { do: 'wallpaper:previous', label: 'Previous wallpaper', icon: 'wallpaper' }, hint: 'changes at once, as a tap of Win+Shift+W does' },
  { group: 'Project Night Sky', label: 'Choose a wallpaper folder', icon: 'folder', value: { do: 'wallpaper:folder', label: 'Wallpaper folder', icon: 'folder' }, hint: 'its pictures and videos, subfolders too' },
  { group: 'Project Night Sky', label: 'Random wallpaper', icon: 'shuffle', value: { do: 'wallpaper:random', label: 'Random wallpaper', icon: 'wallpaper' } },
  { group: 'Project Night Sky', label: 'Choose wallpaper', icon: 'wallpaper', value: { do: 'wallpaper:pick', label: 'Choose wallpaper', icon: 'wallpaper' }, hint: 'the full-screen picker: turn to move, press to set' },
  { group: 'Project Night Sky', label: 'Keep wallpaper', icon: 'lock', value: { do: 'wallpaper:keep', label: 'Keep wallpaper', icon: 'wallpaper' }, hint: 'the wallpaper in use stays: rotation waits until you press it again' },
  { group: 'Project Night Sky', label: 'Never show this wallpaper', icon: 'x', value: { do: 'wallpaper:never', label: 'Never show this', icon: 'wallpaper' }, hint: 'hidden from rotation and the picker, and the next one comes; Settings shows it again' },
  { group: 'Project Night Sky', label: 'Edit widgets', icon: 'layout', value: { do: 'widgets:edit', label: 'Widgets', icon: 'layout' }, hint: 'arrange the desktop widgets: drag, resize, restyle; Esc leaves' },
  { group: 'Project Night Sky', label: 'Right-click menu', icon: 'more', value: { do: 'menu:context', label: 'Menu', icon: 'more' }, hint: 'what you can do with what\'s selected in File Explorer or on the desktop' },
  { group: 'Project Night Sky', label: 'Idle clock', icon: 'clock', value: { do: 'widgets:idle', label: 'Idle clock', icon: 'clock' }, hint: 'your windows give way to the wallpaper and one large clock, until you touch anything' },
  { group: 'Project Night Sky', label: 'Widget curtain', icon: 'lock', value: { do: 'widgets:curtain', label: 'Curtain', icon: 'lock' }, hint: 'hides what the desktop widgets say, or shows it again' },
  { group: 'Project Night Sky', label: 'Night Sky Files', icon: 'folder', value: { do: 'files:open', label: 'Files', icon: 'folder' }, hint: 'a small window on your files; for one folder, its path after files:open:' },
  { group: 'Project Night Sky', label: 'Wallpaper before', icon: 'history', value: { do: 'wallpaper:back', label: 'Wallpaper before', icon: 'wallpaper' }, hint: 'back through what was shown, newest first' },
  { group: 'Project Night Sky', label: 'Use a wallpaper set', icon: 'wallpaper', value: { do: 'wallpaper:set:Everything', label: 'Wallpapers: Everything', icon: 'wallpaper' }, hint: 'Everything; for another set, its name after wallpaper:set: (Settings › Wallpaper shows each one\'s)' },
  { group: 'Rings', label: 'Sound', icon: 'speaker', value: { do: 'list:sound', label: 'Sound', icon: 'speaker' }, hint: 'output device, each app\'s volume' },
  { group: 'Meaning', label: 'App wheel', icon: 'apps', value: 'wheel:app' },
  // Media
  { group: 'Media', label: 'Play / pause', icon: 'play', value: { do: 'media:play_pause', label: 'Play / pause', icon: 'play' } },
  { group: 'Media', label: 'Next track', icon: 'next', value: { do: 'media:next', label: 'Next', icon: 'next' } },
  { group: 'Media', label: 'Previous track', icon: 'previous', value: { do: 'media:previous', label: 'Previous', icon: 'previous' } },
  { group: 'Media', label: 'Back 10 s', icon: 'rewind', value: { do: 'media:seek:-10', label: 'Back 10 s', icon: 'rewind' } },
  { group: 'Media', label: 'Forward 10 s', icon: 'forward', value: { do: 'media:seek:+10', label: 'Forward 10 s', icon: 'forward' } },
  { group: 'Media', label: 'Shuffle', icon: 'shuffle', value: { do: 'media:shuffle', label: 'Shuffle', icon: 'shuffle' } },
  { group: 'Media', label: 'Repeat', icon: 'repeat', value: { do: 'media:repeat', label: 'Repeat', icon: 'repeat' } },
  // Sound
  { group: 'Sound', label: 'Microphone on / off', icon: 'mic', value: { do: 'mic:toggle', label: 'Microphone', icon: 'mic' } },
  { group: 'Sound', label: 'Mute everything', icon: 'mute', value: { do: 'mute:master', label: 'Mute all', icon: 'mute' } },
  { group: 'Sound', label: 'Mute the app in front', icon: 'mute', value: { do: 'mute:focused', label: 'Mute app', icon: 'mute' } },
  // Windows
  { group: 'Windows', label: 'Screenshot', icon: 'screenshot', value: { do: 'keys:win+shift+s', label: 'Screenshot', icon: 'screenshot' } },
  { group: 'Windows', label: 'Clipboard history', icon: 'clipboard', value: { do: 'keys:win+v', label: 'Clipboard', icon: 'clipboard' } },
  { group: 'Windows', label: 'Task view', icon: 'taskview', value: { do: 'keys:win+tab', label: 'Task view', icon: 'taskview' } },
  { group: 'Windows', label: 'Show desktop', icon: 'window', value: { do: 'keys:win+d', label: 'Desktop', icon: 'window' } },
  { group: 'Windows', label: 'All windows', icon: 'layout', value: { do: 'window:all', label: 'All windows', icon: 'layout' }, hint: 'every open window at once, with your desktops: click one, type to find it, or use the arrows and Enter' },
  { group: 'Windows', label: 'Keep window on top', icon: 'window', value: { do: 'window:top', label: 'Keep on top', icon: 'window' }, hint: 'the window in front stays above the others, its edge lit; again lets it go' },
  { group: 'Windows', label: 'Picture in picture', icon: 'pip', value: { do: 'window:pip', label: 'Picture in picture', icon: 'pip' }, hint: 'the window in front, live and small in a corner: drag, size with the wheel, click to go to it' },
  { group: 'Windows', label: 'End the program in front', icon: 'close', value: { do: 'window:end', label: 'End program', icon: 'close' }, hint: 'for one that hangs: asks, and a second press ends it without saving' },
  { group: 'Windows', label: 'Search', icon: 'search', value: { do: 'keys:win+s', label: 'Search', icon: 'search' } },
  { group: 'Windows', label: 'File Explorer', icon: 'folder', value: { do: 'keys:win+e', label: 'Files', icon: 'folder' } },
  { group: 'Windows', label: 'Emoji', icon: 'heart', value: { do: 'keys:win+period', label: 'Emoji', icon: 'heart' } },
  { group: 'Windows', label: 'Lock', icon: 'lock', value: { do: 'system:lock', label: 'Lock', icon: 'lock' } },
  { group: 'Project Night Sky', label: 'Taskbar', icon: 'dock', value: { do: 'nightsky:dock', label: 'Taskbar', icon: 'dock' }, hint: 'moves round the dock and its panels' },
  { group: 'Project Night Sky', label: 'Dashboard', icon: 'chart', value: { do: 'nightsky:dashboard', label: 'Dashboard', icon: 'chart' }, hint: 'turn through what plays, the time, the weather' },
  { group: 'Project Night Sky', label: 'Start', icon: 'apps', value: { do: 'nightsky:start', label: 'Start', icon: 'apps' }, hint: 'opens Night Sky Start' },
  { group: 'Project Night Sky', label: 'Look up', icon: 'search', value: { do: 'nightsky:lookup', label: 'Look up', icon: 'search' }, hint: 'the selected words, or the word at the caret, in a dictionary or search (quick lookup on)' },
  { group: 'Project Night Sky', label: 'Hardware monitor', icon: 'chart', value: { do: 'nightsky:monitor', label: 'Monitor', icon: 'chart' }, hint: 'processor, memory, graphics, disk and network on the island; again hides it' },
  { group: 'Project Night Sky', label: 'Show or hide island', icon: 'island', value: { do: 'nightsky:island', label: 'Island', icon: 'island' }, hint: 'tucks away what lasts on the island, or brings it back' },
  { group: 'Project Night Sky', label: 'Plain look', icon: 'reset', value: { do: 'nightsky:plain', label: 'Plain look', icon: 'reset' }, hint: 'plain Graphite, for a look you can\'t read; again, yours is back' },
  { group: 'Project Night Sky', label: 'Island detail', icon: 'reader', value: { do: 'nightsky:expand', label: 'Island detail', icon: 'reader' }, hint: 'opens what the island shows, or lets it go small' },
  { group: 'Project Night Sky', label: 'Swap activities', icon: 'switch', value: { do: 'nightsky:swap', label: 'Swap activities', icon: 'switch' }, hint: 'music and the timer change places' },
  { group: 'Project Night Sky', label: 'Settings', icon: 'settings', value: { do: 'nightsky:settings', label: 'Settings', icon: 'settings' } },
  { group: 'Project Night Sky', label: 'Timer · 5 min', icon: 'timer', value: { do: 'countdown:5', label: 'Timer', icon: 'timer' }, hint: 'a live activity; again adds 5 minutes' },
  { group: 'Project Night Sky', label: 'Clipboard', icon: 'clipboard', value: { do: 'nightsky:clipboard', label: 'Clipboard', icon: 'clipboard' }, hint: "what you've copied, to paste again" },
  { group: 'Project Night Sky', label: 'All shortcuts', icon: 'keyboard', value: { do: 'nightsky:keys', label: 'Shortcuts', icon: 'keyboard' }, hint: "the front app's and Project Night Sky's" },
  { group: 'Project Night Sky', label: 'Copy the sign-in code', icon: 'copy', value: { do: 'code:copy', label: 'Copy code', icon: 'copy' }, hint: 'the one on the island, from a notification' },
  { group: 'Project Night Sky', label: 'Keep awake', icon: 'awake', value: { do: 'awake:toggle', label: 'Keep awake', icon: 'awake' }, hint: 'the PC and its screen stay on; again lets it sleep' },
  { group: 'Project Night Sky', label: 'Keep awake for 1 hour', icon: 'awake', value: { do: 'awake:60', label: 'Awake 1 h', icon: 'awake' } },
  { group: 'Project Night Sky', label: 'Keep awake for 2 hours', icon: 'awake', value: { do: 'awake:120', label: 'Awake 2 h', icon: 'awake' } },
  { group: 'Project Night Sky', label: 'Keep awake while this app runs', icon: 'awake', value: { do: 'awake:app', label: 'Awake with app', icon: 'awake' }, hint: 'the app in front; it ends when the app does' },
  { group: 'Project Night Sky', label: 'Stopwatch', icon: 'timer', value: { do: 'stopwatch', label: 'Stopwatch', icon: 'timer' }, hint: 'starts, pauses and goes on' },
  // Virtual desktops: what Windows has no key for, and the rest.
  { group: 'Desktops', label: 'Desktops wheel', icon: 'desktops', value: 'wheel:desktops', hint: 'go to, new, move the window in front, close' },
  { group: 'Desktops', label: 'Desktops panel', icon: 'dock', value: { do: 'desktop:panel', label: 'Desktops', icon: 'desktops' }, hint: 'every desktop with its apps, to rename and reorder' },
  { group: 'Desktops', label: 'Next desktop', icon: 'next', value: { do: 'desktop:next', label: 'Next desktop', icon: 'next' } },
  { group: 'Desktops', label: 'Previous desktop', icon: 'previous', value: { do: 'desktop:previous', label: 'Previous desktop', icon: 'previous' } },
  ...[1, 2, 3, 4].map((n): Choice => ({ group: 'Desktops', label: `Go to desktop ${n}`, icon: 'desktops', value: { do: `desktop:go:${n}`, label: `Desktop ${n}`, icon: 'desktops' } })),
  { group: 'Desktops', label: 'New desktop', icon: 'add', value: { do: 'desktop:new', label: 'New desktop', icon: 'add' } },
  { group: 'Desktops', label: 'Close this desktop', icon: 'close', value: { do: 'desktop:close', label: 'Close desktop', icon: 'close' }, hint: 'its windows go to the one beside it' },
  { group: 'Desktops', label: 'Window to the desktop left', icon: 'previous', value: { do: 'desktop:move:previous', label: 'Window left', icon: 'previous' }, hint: 'the window in front, and you go with it' },
  { group: 'Desktops', label: 'Window to the desktop right', icon: 'next', value: { do: 'desktop:move:next', label: 'Window right', icon: 'next' }, hint: 'the window in front, and you go with it' },
  { group: 'Desktops', label: 'Window to a new desktop', icon: 'new_folder', value: { do: 'desktop:move:new', label: 'Window to new', icon: 'new_folder' } },
  { group: 'Desktops', label: 'On every desktop', icon: 'star', value: { do: 'desktop:pin', label: 'On every desktop', icon: 'star' }, hint: 'the window in front, or back to one desktop' },
  // Editing
  { group: 'Editing', label: 'Copy', icon: 'copy', value: { do: 'keys:ctrl+c', label: 'Copy', icon: 'copy' } },
  { group: 'Editing', label: 'Paste', icon: 'paste', value: { do: 'keys:ctrl+v', label: 'Paste', icon: 'paste' } },
  { group: 'Editing', label: 'Undo', icon: 'undo', value: { do: 'keys:ctrl+z', label: 'Undo', icon: 'undo' } },
  { group: 'Editing', label: 'Redo', icon: 'redo', value: { do: 'keys:ctrl+y', label: 'Redo', icon: 'redo' } },
  { group: 'Editing', label: 'Save', icon: 'save', value: { do: 'keys:ctrl+s', label: 'Save', icon: 'save' } },
  // Your own
  { group: 'Your own', label: 'Press a shortcut…', icon: 'keyboard', value: '', ask: 'shortcut' },
  { group: 'Your own', label: 'Open a program, file or link…', icon: 'open', value: '', ask: 'program' },
  { group: 'Your own', label: 'Type text…', icon: 'type', value: '', ask: 'text' },
  { group: 'Your own', label: 'Run a command…', icon: 'terminal', value: '', ask: 'command' },
  { group: 'Your own', label: 'Run a script…', icon: 'code', value: '', ask: 'script' },
  { group: 'Your own', label: 'Nothing', icon: 'x', value: { do: 'none', label: 'Nothing', icon: 'x' } },
  // Knob turns
  { group: 'Knob', label: 'Volume of what plays', icon: 'volume', value: { turn: 'volume:playing', label: 'Volume', icon: 'volume' }, turn: true },
  { group: 'Knob', label: 'Windows volume', icon: 'volume', value: { turn: 'volume:master', label: 'Volume', icon: 'volume' }, turn: true },
  { group: 'Knob', label: 'Volume of the app in front', icon: 'volume', value: { turn: 'volume:focused', label: 'App volume', icon: 'volume' }, turn: true },
  { group: 'Knob', label: 'Scrub (move through media)', icon: 'scrub', value: { turn: 'seek:5', label: 'Scrub', icon: 'scrub' }, turn: true },
  { group: 'Knob', label: 'Scroll', icon: 'scroll', value: { turn: 'scroll:vertical:120', label: 'Scroll', icon: 'scroll' }, turn: true },
  { group: 'Knob', label: 'Scroll sideways', icon: 'scroll', value: { turn: 'scroll:horizontal:120', label: 'Scroll sideways', icon: 'scroll' }, turn: true },
  { group: 'Knob', label: 'Zoom', icon: 'zoom', value: { left: 'keys:ctrl+minus', right: 'keys:ctrl+equals', label: 'Zoom', icon: 'zoom' }, turn: true },
  { group: 'Knob', label: 'Switch tabs', icon: 'next_tab', value: { left: 'keys:ctrl+shift+tab', right: 'keys:ctrl+tab', label: 'Tabs', icon: 'next_tab' }, turn: true },
  { group: 'Knob', label: 'Switch desktops', icon: 'desktops', value: { left: 'desktop:previous', right: 'desktop:next', label: 'Desktops', icon: 'desktops' }, turn: true },
  { group: 'Knob', label: 'See-through window', icon: 'window', value: { left: 'window:opacity:-5', right: 'window:opacity:+5', label: 'See-through', icon: 'window' }, hint: 'how much of the window in front shows, from 20% up', turn: true },
  { group: 'Knob', label: 'Screen brightness', icon: 'brightness', value: { left: 'brightness:-5', right: 'brightness:+5', label: 'Brightness', icon: 'brightness' }, turn: true },
  { group: 'Knob', label: 'Nothing', icon: 'x', value: { turn: 'none', label: 'Nothing', icon: 'x' }, turn: true },
]

/** What a key or mouse button can do beyond any action: what the dial's controls do. */
export const MAPPING_CHOICES: Choice[] = [
  { group: 'Project Night Sky controls', label: 'System wheel', icon: 'wheel', value: 'side_left_lower', hint: 'hold and flick, or press and pick' },
  { group: 'Project Night Sky controls', label: 'App wheel', icon: 'apps', value: 'side_right_lower', hint: 'what the app in front can do' },
  { group: 'Project Night Sky controls', label: 'Keys wheel', icon: 'keyboard', value: 'wheel:keys', hint: 'back, forward and the rest for the app in front' },
  { group: 'Project Night Sky controls', label: 'Volume up', icon: 'volume', value: 'knob_right', hint: 'or what the app in front turns instead' },
  { group: 'Project Night Sky controls', label: 'Volume down', icon: 'volume', value: 'knob_left', hint: 'or what the app in front turns instead' },
  { group: 'Project Night Sky controls', label: 'Play / pause', icon: 'play', value: 'knob_click' },
  { group: 'Project Night Sky controls', label: 'The main thing', icon: 'wheel', value: 'top_middle', hint: 'full screen, or whatever the app in front does most' },
  { group: 'Project Night Sky controls', label: 'Previous', icon: 'previous', value: 'top_left' },
  { group: 'Project Night Sky controls', label: 'Next', icon: 'next', value: 'top_right' },
  { group: 'Project Night Sky controls', label: 'Back', icon: 'rewind', value: 'side_left_upper' },
  { group: 'Project Night Sky controls', label: 'Forward', icon: 'forward', value: 'side_right_upper' },
]

/** What a mapping does, in words. */
export function mappingName(v: Value | null | undefined): string {
  if (!v) return ''
  const text = valueText(v)
  const known = [...MAPPING_CHOICES, ...CHOICES].find((c) => c.value && valueText(c.value) === text)
  if (typeof v !== 'string' && v.label) return v.label
  return known?.label ?? deskWords(text) ?? text
}

/** A desktop action in words, or nothing if it isn't one. */
export function deskWords(text: string): string | null {
  if (text === 'wheel:desktops') return 'Desktops wheel'
  const m = /^desktop:(go|move|send):(\d+)$/.exec(text)
  if (m) return m[1] === 'go' ? `Go to desktop ${m[2]}` : `Window to desktop ${m[2]}${m[1] === 'send' ? ', staying here' : ''}`
  const words: Record<string, string> = {
    'desktop:next': 'Next desktop', 'desktop:previous': 'Previous desktop', 'desktop:new': 'New desktop', 'desktop:close': 'Close this desktop',
    'desktop:move:next': 'Window to the desktop right', 'desktop:move:previous': 'Window to the desktop left', 'desktop:move:new': 'Window to a new desktop',
    'desktop:send:next': 'Window right, staying here', 'desktop:send:previous': 'Window left, staying here', 'desktop:send:new': 'Window to a new desktop, staying here',
    'desktop:pin': 'On every desktop', 'desktop:panel': 'Desktops panel',
  }
  return words[text] ?? null
}

/** The keys that do something with desktops, a run of digits told once: Ctrl Alt Shift 1…9. */
export function deskKeys(map: Record<string, Value>): { caps: string[]; words: string }[] {
  const goes = new Map<string, number[]>()
  const rest: { caps: string[]; words: string }[] = []
  for (const [trigger, v] of Object.entries(map)) {
    const text = valueText(v)
    if (trigger.startsWith('mouse') || deskWords(text) === null) continue
    const go = /^desktop:go:(\d)$/.exec(text)
    const at = trigger.lastIndexOf('+')
    if (go && trigger.slice(at + 1) === go[1]) {
      const held = trigger.slice(0, at)
      goes.set(held, [...(goes.get(held) ?? []), Number(go[1])])
    } else {
      rest.push({ caps: triggerCaps(trigger), words: mappingName(v) })
    }
  }
  const runs = [...goes.entries()].map(([held, ns]) => {
    ns.sort((a, b) => a - b)
    const [first, last] = [ns[0], ns[ns.length - 1]]
    const one = ns.length === 1
    return { caps: [...caps(held), one ? `${first}` : `${first}…${last}`], words: one ? `Go to desktop ${first}` : `Go to desktop ${first} to ${last}` }
  })
  return [...runs, ...rest.sort((a, b) => a.words.localeCompare(b.words))]
}

const BUTTON_NAMES: Record<string, string> = { mouse3: 'Middle button', mouse4: 'Back button', mouse5: 'Forward button' }

/** A key or button as key caps. */
export const triggerCaps = (trigger: string) => (BUTTON_NAMES[trigger] ? [BUTTON_NAMES[trigger]] : caps(trigger))

/** Shortcuts that belong to Windows and can't work, or shouldn't be taken. */
const WINDOWS_KEEPS = ['alt+tab', 'alt+f4', 'ctrl+alt+delete', 'ctrl+shift+esc', 'ctrl+esc', 'win+l', 'win+d', 'win+tab']
const HOLDS = /^(ctrl|alt|shift|win)\+/

/** Why a key or button can't be mapped, or nothing if it can. */
export function mappingProblem(trigger: string): string | null {
  if (trigger.startsWith('mouse')) return null
  if (WINDOWS_KEEPS.includes(trigger)) return 'Windows keeps this one for itself'
  const held = trigger.split('+').slice(0, -1)
  const key = trigger.split('+').pop() ?? ''
  const fkey = /^f\d+$/.test(key)
  if (!HOLDS.test(trigger) && !fkey) return "On its own this key couldn't be used for anything else. Hold Ctrl, Alt or Shift with it."
  if (held.length === 1 && held[0] === 'shift' && key.length === 1) return 'That would stop you typing this capital. Hold Ctrl or Alt with it.'
  return null
}

/** Text of a value for display (what is written in the file). */
export function valueText(v: Value | null | undefined): string {
  if (!v) return ''
  if (typeof v === 'string') return v
  return v.do ?? v.turn ?? (v.left && v.right ? `${v.left} / ${v.right}` : v.wheel ? `wheel:${v.wheel}` : v.use ?? '')
}

/** Keyboard event to the file's shortcut text, e.g. "ctrl+shift+k". */
export function comboFromEvent(e: KeyboardEvent): string | null {
  const names: Record<string, string> = {
    Escape: 'esc', Enter: 'enter', Tab: 'tab', Space: 'space', Backspace: 'backspace', Delete: 'delete', Insert: 'insert',
    Home: 'home', End: 'end', PageUp: 'pageup', PageDown: 'pagedown', ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up',
    ArrowDown: 'down', Minus: 'minus', Equal: 'equals', Comma: 'comma', Period: 'period', Slash: 'slash', Backslash: 'backslash',
    Semicolon: 'semicolon', Quote: 'quote', BracketLeft: 'bracketleft', BracketRight: 'bracketright', Backquote: 'backtick',
    PrintScreen: 'printscreen',
  }
  const code = e.code
  if (['ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight'].includes(code)) return null
  let key = names[code]
  if (!key && code.startsWith('Key')) key = code.slice(3).toLowerCase()
  if (!key && code.startsWith('Digit')) key = code.slice(5)
  if (!key && /^F\d+$/.test(code)) key = code.toLowerCase()
  if (!key) return null
  const mods = [e.ctrlKey && 'ctrl', e.altKey && 'alt', e.shiftKey && 'shift', e.metaKey && 'win'].filter(Boolean)
  return [...mods, key].join('+')
}

/** Keys named by what is printed on them. */
const KEY_SIGNS: Record<string, string> = {
  equals: '=', minus: '-', comma: ',', period: '.', slash: '/', backslash: '\\', semicolon: ';', quote: "'",
  bracketleft: '[', bracketright: ']', backtick: '`',
}

/** The typing keys by their place, which is all that Alt can be held with:
 * Tab, Esc, Enter and the arrows have work of their own then. */
export const typingKey = (code: string) => /^(Key[A-Z]|Digit\d|Minus|Equal|Bracket(Left|Right)|Semicolon|Quote|Backquote|(Intl)?Backslash|Comma|Period|Slash)$/.test(code)

/** What a key types here, from the layout if it's known, or what it has on most keyboards. */
export const placeCap = (code: string, layout?: { get(code: string): string | undefined }) =>
  layout?.get(code)?.toUpperCase() || (code === 'IntlBackslash' ? '\\' : caps(comboFromEvent({ code } as KeyboardEvent) ?? code)[0])

/** "ctrl+shift+k" → key cap names. */
export const caps = (combo: string) =>
  combo.split('+').map((k) => KEY_SIGNS[k] ?? (k.length === 1 ? k.toUpperCase() : k.charAt(0).toUpperCase() + k.slice(1)))

const COLUMNS = 'VS Code selects a column with this while you type'
/** What common apps do with keys in Project Night Sky's Ctrl+Alt+Shift family, from their
 * own lists of default shortcuts. A shortcut Project Night Sky takes never reaches them. */
const APP_KEYS: Record<string, string> = {
  'ctrl+alt+shift+up': COLUMNS,
  'ctrl+alt+shift+down': COLUMNS,
  'ctrl+alt+shift+left': COLUMNS,
  'ctrl+alt+shift+right': COLUMNS,
  'ctrl+alt+shift+pageup': COLUMNS,
  'ctrl+alt+shift+pagedown': 'VS Code selects a column with this, and Word selects to the bottom of the window',
  'ctrl+alt+shift+l': 'VS Code opens Quick Chat with this',
  'ctrl+alt+shift+backtick': 'VS Code opens a terminal in a new window with this',
  'ctrl+alt+shift+s': 'Word opens Styles with this',
  'ctrl+alt+shift+f9': 'Excel recalculates every open workbook with this',
  'ctrl+alt+shift+n': 'OneNote makes a subpage with this',
  'ctrl+alt+shift+o': 'OneNote opens a section with this',
  'ctrl+alt+shift+i': 'Firefox and Zen open the Browser Toolbox with this',
  'ctrl+alt+shift+c': 'Zen copies the address as a Markdown link with this',
  'ctrl+alt+shift+1': 'Firefox starts or stops its profiler with this, and Word types ¡',
  'ctrl+alt+shift+2': 'Firefox captures a profile with this',
  'ctrl+alt+shift+slash': 'Word types ¿ with this',
}
const HELD_ORDER = ['ctrl', 'alt', 'shift', 'win']

/** What a common app already does with this key, or nothing. */
export function appUse(trigger: string): string | null {
  const parts = trigger.toLowerCase().split('+')
  const key = parts.pop() ?? ''
  const held = parts.sort((a, b) => HELD_ORDER.indexOf(a) - HELD_ORDER.indexOf(b))
  return APP_KEYS[[...held, key].join('+')] ?? null
}
