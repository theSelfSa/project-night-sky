// Every page, drawn from the list: its name and switch, a still picture where
// one helps, what people change, the pages inside it, and the rest under More.
import { Dynamic } from 'solid-js/web'
import { For, Show, createMemo, createSignal } from 'solid-js'
import { go, goUp, place } from '../go'
import { headOf, heroOf } from '../heroes'
import { pageOf, parentOf, settingsOn, setting, subPages, type Page, type Setting } from '../list'
import { heldByCalm } from '../motion'
import { partOf } from '../parts'
import { changedWords, stateOf } from '../states'
import { get, hasDial, goingBack, offWith, putAllBack, status } from '../store'
import { Mark } from './Mark'
import { MainSwitch, Rows, turnOn } from './SettingRow'

/** Rows in the order they're listed, a new box at each change of name. */
function boxes(list: Setting[]) {
  const out: { name: string; rows: Setting[] }[] = []
  for (const s of list) {
    const last = out[out.length - 1]
    if (last && last.name === (s.box ?? '')) last.rows.push(s)
    else out.push({ name: s.box ?? '', rows: [s] })
  }
  return out
}

const Boxes = (props: { list: Setting[] }) => (
  <For each={boxes(props.list)}>
    {(b) => (
      <section>
        <Show when={b.name}><h2>{b.name}</h2></Show>
        <div class="box"><Rows list={b.rows} /></div>
      </section>
    )}
  </For>
)

/** A page inside this one: its name, what it's at, and its switch when it has one of its own. */
export function SubLink(props: { page: Page; switched?: boolean }) {
  const main = () => (props.switched && props.page.main ? setting(props.page.main) : undefined)
  return (
    <div class="sub">
      <button class="sub-link" data-to={props.page.id} onClick={() => go({ page: props.page.id })}>
        <span class="name">{props.page.label}</span>
        <span class="state">{main() && !get(main()!.id) ? '' : stateOf(props.page)}</span>
        <Mark name="go" size={16} />
      </button>
      <Show when={main()}><MainSwitch id={main()!.id} /></Show>
    </div>
  )
}

/** `all`: nothing on the page works, rather than only the rows that are dimmed. */
function OffNote(props: { main: Setting; all: boolean }) {
  return (
    <div class="notice" role="status">
      <span><b>{props.main.title} {/s$/.test(props.main.title) && !/ss$/.test(props.main.title) ? 'are' : 'is'} off</b>, so {props.all ? 'nothing here does anything' : 'the dimmed settings do nothing'}.</span>
      <button class="btn small" onClick={() => void turnOn(props.main)}>Turn on</button>
    </div>
  )
}

/** Settings that wait for motion: they can be set, and nothing moves until then. */
const CalmNote = (props: { so: string }) => (
  <div class="notice" role="status">
    <span><b>Motion is calm now</b>, so {props.so}.</span>
    <button class="btn small" onClick={() => void go({ page: 'motion', id: 'motion.mode' })}>Open Motion</button>
  </div>
)

export default function SettingsPage(props: { id: string }) {
  const page = pageOf(props.id)!
  const up = parentOf(props.id)
  const all = settingsOn(props.id).filter((s) => !s.in && s.id !== page.main)
  const usual = all.filter((s) => !s.top && !s.more && !s.place)
  const after = all.filter((s) => s.place === 'after')
  const more = all.filter((s) => s.more)
  const inside = createMemo(() => subPages(props.id).filter((p) => hasDial() || !p.dial))
  const [open, setOpen] = createSignal(more.some((s) => s.id === place().id))
  const lead = page.lead ?? (page.main ? setting(page.main)?.about : undefined)
  const rows = () => all.filter((s) => hasDial() || !s.dial)
  const off = () => rows().map(offWith).find(Boolean)
  const calmed = () => heldByCalm(props.id, status()?.window_effects?.held_by, (key) => !!get(key))
  const going = createMemo(() => goingBack(all))
  const Hero = heroOf(props.id)
  const Head = headOf(props.id)
  const solo = page.big ? all[0] : undefined
  return (
    <main class="page" data-page={props.id}>
      <header class="head">
        <div class="titles">
          <Show when={up}><button class="up" onClick={goUp}><Mark name="back" size={15} />{up!.label}</button></Show>
          <h1>{page.label}</h1>
        </div>
        <div class="tools">
          <Show when={Head}><Dynamic component={Head!} /></Show>
          <Show when={page.main}><MainSwitch id={page.main!} /></Show>
        </div>
      </header>
      <Show when={lead}><p class="lead">{lead}</p></Show>
      <Show when={off()}>{(main) => <OffNote main={main()} all={rows().every(offWith)} />}</Show>
      <Show when={calmed()}>{(so) => <CalmNote so={so()} />}</Show>
      <Show when={Hero}><Dynamic component={Hero!} /></Show>
      <Show
        when={!solo}
        fallback={<div data-id={solo!.id} class="solo"><Dynamic component={partOf(solo!.ui!)} s={solo!} /></div>}
      >
        <Boxes list={usual} />
      </Show>
      <Show when={inside().length || more.length}>
        <div class="box">
          <For each={inside()}>{(p) => <SubLink page={p} switched={page.switches || p.apart || p.id === 'island/live'} />}</For>
          <Show when={more.length}>
            <div class="sub">
              <button class="sub-link" aria-expanded={open()} onClick={() => setOpen(!open())}>
                <span class="name">More options</span>
                <span class="state">{changedWords(more)}</span>
                <Mark name="go" size={16} class={open() ? 'turned' : ''} />
              </button>
            </div>
            <Show when={open()}><div class="folded"><Rows list={more} /></div></Show>
          </Show>
        </div>
      </Show>
      <Boxes list={after} />
      <Show when={going().back.length > 1}>
        <p class="foot"><button class="link" onClick={() => void putAllBack(all, page.label)}>Put this page back to how it came</button><span>{going().back.length} changed{going().stays && `. ${going().stays}.`}</span></p>
      </Show>
    </main>
  )
}
