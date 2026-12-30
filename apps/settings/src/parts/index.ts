// The controls that are their own, by the name the list gives them. Each file
// is loaded with the first page that needs it.
import { lazy, type Component } from 'solid-js'
import type { Setting } from '../list'

export type PartProps = { s: Setting; main?: boolean }
type Part = Component<PartProps> & { preload?: () => Promise<unknown> }

const from = (load: () => Promise<any>, names: string): [string, Part][] => names.split(' ').map((name) => [name, lazy(async () => ({ default: (await load())[name] as Component<PartProps> }))])

const PARTS = new Map<string, Part>([
  ...from(() => import('./themes'), 'Themes SavedLooks LookBefore Plain Aside ThemePrompt ColoursFrom MatchWallpaper LookFont Layer Studio Export StartStyle ClockStyle SwitcherStyle LargeText'),
  ...from(() => import('./wallpaper'), 'ChangesItself KeepWallpaper WallFolders FillColour ImportHeic NextOnline Scenes LiveScreens LivePause EngineItems PickerStyle Transition PickerKeys LockScene'),
  ...from(() => import('./sets'), 'Sets SetsNote SetInUse RotationWhen RotationTimes RotationLight RotationOrder RotationScreens WallHistory WallHidden'),
  ...from(() => import('./lock'), 'LockOn LockTry LockFrom LockChange LockDesigns'),
  ...from(() => import('./desktop'), 'DockSize PanelsAt LookupAddress OpenFiles Cutouts Desktops DesktopKeys'),
  ...from(() => import('./menu'), 'MenuStyle MenuHow'),
  ...from(() => import('./own'), 'OwnLook'),
  ...from(() => import('./widgets'), 'WidgetList EditWidgets WidgetGallery WidgetDesktops ArrangeWidgets WidgetStyle WidgetFonts'),
  ...from(() => import('./glass'), 'GlassApps GlassInside GlassStop GlassKeys'),
  ...from(() => import('./keys'), 'BuiltIn Mappings OpenKey ItsKey AdminKeys SameAppKey'),
  ...from(() => import('./wheels'), 'Wheels RingApps SteamGames RingGames MostUsed'),
  ...from(() => import('./dial'), 'UseDial DialKeys Typing'),
  ...from(() => import('./apps'), 'AppList AppNote'),
  ...from(() => import('./mods'), 'ModList Windhawk'),
  ...from(() => import('./system'), 'CheckAudio FullVolume SoundPack ObsPassword Govee CodingHook PowerShellHook Extensions Autostart Pause Version SettingsFile Licences Changes Backup StartOver OnlyInFile HelpList Report Log WelcomeAgain'),
])

export const partOf = (name: string): Part => PARTS.get(name)!

/** Has what a page draws at hand, so it comes up whole. */
export const readyParts = (names: (string | undefined)[]) => Promise.all(names.map((n) => n && PARTS.get(n)?.preload?.()).filter(Boolean)).then(() => {}, () => {})
