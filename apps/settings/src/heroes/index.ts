// The still picture, or the few things worth having at hand, at a page's top.
import { lazy, type Component } from 'solid-js'

type Hero = Component & { preload?: () => Promise<unknown> }
const from = (load: () => Promise<any>, name: string): Hero => lazy(async () => ({ default: (await load())[name] as Component }))
const stills = () => import('./stills')
const menu = () => import('./menu')
const wallpaper = () => import('./wallpaper')

const HEROES: Record<string, Hero> = {
  themes: from(() => import('./looks'), 'LooksHero'),
  wallpaper: from(wallpaper, 'WallpaperHero'),
  lock: from(() => import('../parts/lock'), 'LockHero'),
  dock: from(stills, 'DockHero'),
  island: from(stills, 'IslandHero'),
  start: from(stills, 'StartHero'),
  menu: from(menu, 'MenuHero'),
  widgets: from(stills, 'WidgetsHero'),
  windows: from(stills, 'WindowsHero'),
}
export const heroOf = (page: string): Hero | undefined => HEROES[page]

/** Buttons beside a page's name. */
const HEADS: Record<string, Hero> = {
  keys: from(() => import('../parts/mappings'), 'AddShortcut'),
  wallpaper: from(wallpaper, 'WallpaperHead'),
  lock: from(() => import('../parts/lock'), 'LockHead'),
  menu: from(menu, 'MenuHead'),
}
export const headOf = (page: string): Hero | undefined => HEADS[page]
