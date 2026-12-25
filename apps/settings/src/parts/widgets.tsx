// Widgets on their settings pages: what's on the desktop, the gallery, whole
// desktops, and the style they share. The same list the editor changes.
import { For, Show, createSignal, onCleanup, type JSX } from 'solid-js'
import { Mark } from '../components/Mark'
import { say } from '../components/ui'
import { go } from '../go'
import { change, status, tell } from '../store'
import { Desktops, Gallery } from '../widgets/Gallery'
import { Options, PARTS, State, bagOf, partsOf } from '../widgets/options'
import { act, actSaid, editWidgets, follow, gone, here, kindOf, kinds, list, type Widget } from '../widgets/live'

/** Shows what needs Project Night Sky and widgets that are on, or says what's missing. */
function Live(props: { children: JSX.Element }) {
  onCleanup(follow())
  return (
    <Show when={kinds() && here()} fallback={
      <div class="wg-none">
        <Show when={list() && !list()!.on} fallback={<span class="quiet-word">{gone() ? 'They show here while Project Night Sky runs.' : ''}</span>}>
          <span class="quiet-word">Widgets are off.</span><button class="btn" onClick={() => void change('desk.on', true)}>Switch them on</button>
        </Show>
      </div>
    }>{props.children}</Show>
  )
}

export function WidgetList() {
  const many = () => (list()?.screens.length ?? 0) > 1
  const says = (w: Widget, trouble: number[]) => [w.auto ? 'Finds its own place' : 'Where you put it', w.locked && 'locked', trouble.includes(w.id) && 'hard to read here'].filter(Boolean).join(', ')
  return (
    <Live>
      <div class="lines">
        <For each={list()?.screens}>{(s, i) => (
          <>
            <Show when={many()}><div class="after-note quiet-word">Screen {i() + 1}</div></Show>
            <For each={s.widgets} fallback={<p class="empty-line">Nothing on this desktop yet.</p>}>{(w) => {
              const k = () => kindOf(w.kind)
              return (
                <div class="line">
                  <div class="says"><div class="name">{k()?.styles ? `${k()!.group}: ${k()!.name}` : k()?.name}</div><div class="help">{says(w, s.trouble)}</div></div>
                  <Show when={s.trouble.includes(w.id)}><button class="btn small" onClick={() => void act({ do: 'fix', id: w.id }, s.screen)}>Make it readable</button></Show>
                  <button class="btn small quiet" onClick={() => void editWidgets(s.screen, w)}>Change</button>
                  <button class="btn small quiet" aria-label={`Remove ${k()?.title}`} onClick={() => void actSaid({ do: 'remove', id: w.id }, `${k()?.title} removed`, s.screen)}><Mark name="x" size={14} /></button>
                </div>
              )
            }}</For>
          </>
        )}</For>
        <div class="line"><span class="gap" /><button class="btn" onClick={() => void go({ page: 'widgets/gallery' })}>Add a widget</button></div>
      </div>
    </Live>
  )
}

export const EditWidgets = () => <button class="btn primary" onClick={() => void editWidgets()}>Open the editor</button>
export const WidgetGallery = () => <Live><div class="wg-all"><Gallery /></div></Live>
export const WidgetDesktops = () => <Live><div class="wg-all"><Desktops /></div></Live>

export function ArrangeWidgets() {
  const all = async () => { for (const s of list()?.screens ?? []) await actSaid({ do: 'arrange' }, 'Every widget found its place', s.screen) }
  onCleanup(follow())
  return <button class="btn" disabled={!list()?.screens.some((s) => s.widgets.length)} onClick={() => void all()}>Arrange them</button>
}

/** The options all widgets share, on every screen. */
export function WidgetStyle() {
  const [part, setPart] = createSignal('look')
  const bag = bagOf(() => undefined, () => list()?.screens ?? [])
  return (
    <Live>
      <div class="wg-all">
        <div class="wg-tabs" role="group" aria-label="Parts of the style"><For each={partsOf(undefined, true)}>{(p) => <button aria-pressed={part() === p} classList={{ on: part() === p }} onClick={() => setPart(p)}>{PARTS[p]}</button>}</For></div>
        <Options one={undefined} bag={bag} screen={here()!} part={part()} />
        <State all />
      </div>
    </Live>
  )
}

export function WidgetFonts() {
  const fonts = () => status()?.desk?.fonts ?? []
  return (
    <>
      <Show when={fonts().length}><span class="quiet-word">{fonts().join(', ')}</span></Show>
      <button class="btn" onClick={() => void tell({ op: 'widgets', do: 'fonts' }).then((a) => { if (!a) say("The folder didn't open", true) })}>Open the folder</button>
    </>
  )
}
