// What a sub-page is at, said in a few words beside its name.
import { setting, settingsOn, valueWords, type Page, type Setting } from './list'
import { get, hasDial, isChanged, lastStatus, model } from './store'

const some = (list: (string | false | null | undefined)[], none: string) => {
  const said = list.filter(Boolean) as string[]
  if (!said.length) return none
  return said.length > 3 ? `${said.slice(0, 3).join(', ')} and ${said.length - 3} more` : said.join(', ')
}
const word = (id: string) => valueWords(setting(id), get(id))
const low = (t: string) => t.charAt(0).toLowerCase() + t.slice(1)
const many = (n: number, one: string, more = `${one}s`) => `${n} ${n === 1 ? one : more}`

/** How many of a page's switches are on, by name. */
const onOf = (page: string, box?: string) => settingsOn(page).filter((s) => s.kind === 'toggle' && (box === undefined || (s.box ?? '') === box) && (hasDial() || !s.dial))

const SAID: Record<string, () => string> = {
  'themes/colours': () => {
    const mode = get('appearance.mode')
    const from = get('appearance.colour')
    return `${mode ? word('appearance.mode') : 'As Windows is'}, ${from === 'wallpaper' ? "the wallpaper's colours" : from ? 'your own colour' : "the theme's colours"}`
  },
  'themes/mix': () => {
    const n = Object.values(model().appearance?.layers ?? {}).filter(Boolean).length
    return n ? `${many(n, 'part')} from other themes` : "All the theme's own"
  },
  'themes/studio': () => 'Copy a theme and change anything in it',
  'themes/other-apps': () => some([get('exports.terminal') && 'Windows Terminal', get('exports.vscode') && 'VS Code', get('exports.windows_theme') && 'Windows theme'], 'None'),
  'wallpaper/sets': () => {
    const sets = model().wallpaper_sets ?? []
    return sets.length ? many(sets.length, 'set') : 'Everything together, no sets'
  },
  'wallpaper/online': () => some([get('wallpaper_sources.online.daily') !== 'off' && word('wallpaper_sources.online.daily'), get('wallpaper_sources.online.wallhaven') && 'Wallhaven', get('wallpaper_sources.online.bing') && 'Bing', get('wallpaper_sources.online.spotlight') && 'Spotlight', get('wallpaper_sources.online.apod') && 'NASA'].filter((w, i, all) => all.indexOf(w) === i), 'Off'),
  'wallpaper/live': () => (get('live.scene') ? `${String(get('live.scene')).charAt(0).toUpperCase()}${String(get('live.scene')).slice(1)} is playing` : 'No scene'),
  'wallpaper/picker': () => (get('wallpaper.effect') && get('wallpaper.effect') !== 'random' ? 'One transition you chose' : 'A new transition each time'),
  'lock/away': () => (get('desk.idle') ? `A clock after ${many(get('desk.idle_after'), 'minute')}` : 'Off'),
  'dock/hiding': () => {
    const hide = get('dock.hide')
    return hide === 'never' ? 'Never hides' : hide === 'always' ? 'Always hidden until you point' : `Hides ${low(word('dock.hide'))}`
  },
  'dock/clicks': () => some([get('dock.app_volume') && "Wheel turns an app's volume", get('dock.middle') === 'close' ? 'middle-click closes' : 'middle-click opens another'], ''),
  'dock/panels': () => (get('island.notifications') ? 'Clock and notifications together' : 'Clock, sound, Wi-Fi and battery'),
  'island/shows': () => some(onOf('island/shows', '').filter((s) => get(s.id)).map((s, i) => (i ? low(s.title) : s.title)), 'Nothing extra'),
  'island/live': () => {
    if (!get('island.activities')) return 'Off'
    const all = onOf('island/live', 'Where they come from')
    const on = all.filter((s) => get(s.id))
    return on.length === all.length ? 'From everywhere' : `From ${on.length} of ${all.length} places`
  },
  'start/search': () => some([get('start.files') && 'Files', get('start.web_search') && 'the web'], 'Apps and settings only'),
  'start/sides': () => {
    const all = onOf('start/sides')
    const on = all.filter((s) => get(s.id))
    return on.length === all.length ? 'Everything' : `${on.length} of ${all.length} shown`
  },
  'start/files': () => some([get('quick_look.on') && 'Space previews', get('controls.hold_menu') && 'right-click wheel'], 'Off'),
  'widgets/gallery': () => 'Forty widgets, on your wallpaper',
  'widgets/desktops': () => 'Ready-made, and your own',
  'widgets/look': () => 'Colours, type and backgrounds for all of them',
  'windows/alt-tab': () => (lastStatus()?.switcher?.held_off ? "Windhawk's is in charge" : get('switcher.desktops') === 'all' ? 'Every desktop' : 'This desktop'),
  'windows/snapping': () => (get('motion.snap') > 0 ? `Snaps within ${get('motion.snap')} pixels` : 'Off'),
  'windows/effects': () => (get('builtin.effects') ? some([get('motion.minimize') !== 'off' && `Minimise ${low(word('motion.minimize'))}`, get('motion.close') !== 'off' && `close ${low(word('motion.close'))}`], 'Some on') : 'Off'),
  'windows/glass': () => {
    const n = Object.keys(model().glass?.apps ?? {}).length
    return !get('glass.on') ? 'Off' : n ? `${many(n, 'app')} with their own` : get('glass.default.on') ? 'Every app' : 'No apps yet'
  },
  'windows/desktops': () => (get('island.dock_desktops') === 'all' ? 'The dock shows every desktop' : "The dock shows this desktop's windows"),
  'keys/windows': () => {
    const all = settingsOn('keys/windows').filter((s) => s.kind === 'toggle')
    const on = all.filter((s) => get(s.id))
    return on.length === all.length ? 'All of them are Project Night Sky’s' : on.length ? `${on.length} of ${all.length} are Project Night Sky’s` : 'All Windows’ own'
  },
  'wheels/apps-games': () => {
    const n = (model().launch?.apps ?? []).length + (model().launch?.games ?? []).length
    return `${n ? many(n, 'app and game', 'apps and games') : 'None of your own'}${get('launch.steam') ? ', and Steam' : ''}`
  },
  'dial/typing': () => 'Practise writing with the dial',
  'nightsky/changes': () => {
    const n = model().changes?.length ?? 0
    return n ? `${many(n, 'change')} you can undo` : 'Nothing changed yet'
  },
  'nightsky/help': () => 'What isn’t working, and why',
}

/** A page's rows, said by how many you've changed. */
export function changedWords(list: Setting[]) {
  const n = list.filter(isChanged).length
  return `${many(list.length, 'setting')}, ${n ? `${n} changed` : list.length === 1 ? 'as it came' : 'all as they came'}`
}

export const stateOf = (page: Page) => {
  try {
    return SAID[page.id]?.() ?? changedWords(settingsOn(page.id).filter((s) => !s.in))
  } catch {
    // Settings that aren't all there yet say nothing rather than break the page.
    return ''
  }
}
