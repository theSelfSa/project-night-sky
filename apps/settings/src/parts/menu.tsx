// The right-click menu's styles as pictures to choose from, and how to use it.
import { For, Show, createSignal, onCleanup, onMount } from 'solid-js'
import { Seg } from '../components/ui'
import { MENU_SHAPE, MenuPicture } from '../heroes/menu'
import { menuPictures, menuTheme, ownStyle, setStyle, styleCalled, styleNow, themesStyle } from '../menu'
import { MENU_FORMS } from '../model'
import { hasDial } from '../store'

const IDS = MENU_FORMS.map((f) => f.id)

export function MenuStyle() {
  let grid: HTMLDivElement | undefined
  const [size, setSize] = createSignal<[number, number] | null>(null)
  onMount(() => {
    // Pictures as large as the tiles have them, once the window rests at its size.
    let rest: number | undefined
    const eye = new ResizeObserver(() => {
      clearTimeout(rest)
      rest = window.setTimeout(() => {
        const box = grid?.querySelector('.menu-shot')?.getBoundingClientRect()
        // In steps, so a window being drawn wider isn't drawn for at each.
        if (box?.width) { const w = Math.ceil(box.width / 20) * 20; setSize([w, Math.round(w / MENU_SHAPE)]) }
      }, size() ? 250 : 0)
    })
    eye.observe(grid!)
    onCleanup(() => { eye.disconnect(); clearTimeout(rest) })
  })
  const drawn = menuPictures(() => IDS, size)
  return (
    <>
      <div class="bar">
        <Seg label="Where the style comes from" items={[{ value: 'theme', label: "The theme's" }, { value: 'own', label: 'The same in every theme' }]} value={ownStyle() ? 'own' : 'theme'} onChange={(v) => v !== (ownStyle() ? 'own' : 'theme') && void setStyle(v === 'own' ? themesStyle() : '')} />
        <Show when={!ownStyle()}><span class="quiet-word">{menuTheme()} comes with {styleCalled(themesStyle())}.</span></Show>
      </div>
      <div ref={grid} class="menu-grid" role="radiogroup" aria-label="Style">
        <For each={MENU_FORMS}>
          {(f) => (
            <button class="pk-tile" classList={{ cur: styleNow() === f.id }} role="radio" aria-checked={styleNow() === f.id} onClick={() => ownStyle() !== f.id && void setStyle(f.id)}>
              <span class="menu-shot"><MenuPicture style={f.id} url={drawn()[f.id]} /></span>
              <span class="pk-name">{f.name}</span>
              <span class="pk-what">{f.what}</span>
            </button>
          )}
        </For>
      </div>
    </>
  )
}

const HOW: [string, string, boolean?][] = [
  ['Click', 'Right-click, then click an option. Clicking beside the menu, or Esc, closes it.'],
  ['In one move', 'Hold the right button, point at an option and let go.'],
  ['Lists', 'Open with, Apps and More open a list. Scroll through it, or type a name. More has everything in Windows’ own menu.'],
  ['Dragging files', 'Drag with the right button, and moving, copying and a shortcut are options where you let go.'],
  ['Keyboard', 'Arrows go round, Enter chooses and Esc goes back a step.'],
  ['Dial', 'Turn to go round, press to choose.', true],
  ['Windows’ own menu', 'Hold Shift and right-click.'],
]
export const MenuHow = () => (
  <div class="lines"><For each={HOW.filter((k) => !k[2] || hasDial())}>{([how, what]) => <div class="line"><div class="says"><div class="name">{how}</div><div class="help">{what}</div></div></div>}</For></div>
)
