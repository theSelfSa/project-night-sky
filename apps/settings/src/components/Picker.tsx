// Choosing what a control or wheel slot does: a searchable sheet of plain
// choices, a shortcut recorder, and a way back to the built-in action.
import { For, Show, createMemo, createSignal } from 'solid-js'
import type { Value } from '../api'
import { CHOICES, type Choice, caps, comboFromEvent, valueText } from '../model'
import { Sheet, focusSoon } from './Sheet'
import { Icon } from './ui'

type Props = {
  title: string
  subtitle?: string
  /** Knob turns get turn choices; keys and slots get actions. */
  turn: boolean
  /** Hide grammar choices (wheel slots cannot open wheels). */
  plain?: boolean
  current: Value | null
  builtin?: Value | null
  builtinName?: string
  /** Choices shown first (e.g. what this kind of app can do). */
  extra?: Choice[]
  onPick: (v: Value) => void
  onReset?: () => void
  onClose: () => void
}

const same = (a: Value | null | undefined, b: Value | null | undefined) => valueText(a) === valueText(b) && valueText(a) !== ''

export default function Picker(props: Props) {
  const [query, setQuery] = createSignal('')
  const [ask, setAsk] = createSignal<Choice['ask'] | null>(null)
  const [text, setText] = createSignal('')
  const [combo, setCombo] = createSignal('')
  const [hi, setHi] = createSignal(0)

  const choices = createMemo(() => {
    const q = query().toLowerCase()
    return [...(props.extra ?? []), ...CHOICES.filter((c) => !!c.turn === props.turn && !(props.plain && c.group === 'Meaning'))]
      .filter((c) => !q || `${c.label} ${c.group} ${c.hint ?? ''}`.toLowerCase().includes(q))
  })
  const groups = createMemo(() => {
    const out: { name: string; items: Choice[] }[] = []
    for (const c of choices()) {
      const g = out.find((x) => x.name === c.group)
      if (g) g.items.push(c)
      else out.push({ name: c.group, items: [c] })
    }
    return out
  })

  const choose = (c: Choice) => {
    if (c.ask) {
      setAsk(c.ask)
      setText('')
      setCombo('')
      return
    }
    props.onPick(c.value)
  }

  let list: HTMLDivElement | undefined
  const moveTo = (index: number) => {
    setHi(index)
    list?.querySelector('.choice.hi')?.scrollIntoView({ block: 'nearest' })
  }
  let search: HTMLInputElement | undefined
  let recorder: HTMLDivElement | undefined

  // In the search box arrows move and Enter picks; on the recorder, keys are the
  // shortcut (Tab alone still leaves it). Esc steps back; the sheet does the rest.
  const onKey = (e: KeyboardEvent) => {
    const plainKey = !e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey
    if (ask() === 'shortcut' && document.activeElement === recorder && !(e.key === 'Tab' && plainKey)) {
      e.preventDefault()
      e.stopPropagation()
      if (e.code === 'Escape' && plainKey) setAsk(null)
      else {
        const c = comboFromEvent(e)
        if (c) setCombo(c)
      }
      return true
    }
    if (e.key === 'Escape' && ask()) {
      e.preventDefault()
      e.stopPropagation()
      setAsk(null)
      return true
    }
    if (ask() || document.activeElement !== search) return false
    if (e.key === 'ArrowDown') moveTo(Math.min(hi() + 1, choices().length - 1))
    else if (e.key === 'ArrowUp') moveTo(Math.max(hi() - 1, 0))
    else if (e.key === 'Enter' && choices()[hi()]) choose(choices()[hi()])
    else return false
    e.preventDefault()
    return true
  }

  const finishAsk = () => {
    const kind = ask()
    const t = text().trim()
    if (kind === 'shortcut' && combo()) props.onPick({ do: `keys:${combo()}`, label: caps(combo()).join('+'), icon: 'keyboard' })
    else if (kind === 'program' && t) props.onPick({ do: `run:${t}`, label: t.split(/[\\/]/).pop() || t, icon: 'open' })
    else if (kind === 'text' && t) props.onPick({ do: `text:${t}`, label: 'Type text', icon: 'type' })
    else if (kind === 'command' && t) props.onPick({ do: `exec:${t}`, label: t.split(' ')[0], icon: 'terminal' })
    else if (kind === 'script' && t) props.onPick({ do: `script:${t.replace(/\.luau$/, '')}`, label: t, icon: 'code' })
  }
  const askTitle: Record<string, string> = {
    shortcut: 'Press the shortcut on your keyboard',
    program: 'Program, file, folder or web address',
    text: 'Text to type',
    command: 'Command to run (no window opens)',
    script: 'Script name (in the scripts folder)',
  }
  const placeholder: Record<string, string> = {
    program: 'C:\\Apps\\Photoshop.exe or https://…',
    text: 'Best regards',
    command: 'adb shell input keyevent 26',
    script: 'date',
  }

  return (
    <Sheet label={props.title} onClose={props.onClose} onKey={onKey}>
      <header>
        <div class="t">{props.title}</div>
        <Show when={props.subtitle}><div class="s">{props.subtitle}</div></Show>
      </header>
      <Show
        when={!ask()}
        fallback={
          <>
            <div class="recorder">
              <div>{askTitle[ask()!]}</div>
              <Show
                when={ask() === 'shortcut'}
                fallback={<input ref={focusSoon} class="field" style={{ 'margin-top': '14px' }} aria-label={askTitle[ask()!]} value={text()} placeholder={placeholder[ask()!]} onInput={(e) => setText(e.currentTarget.value)} onKeyDown={(e) => e.key === 'Enter' && finishAsk()} />}
              >
                <div class="keys" tabindex="0" role="textbox" aria-readonly="true" aria-label={askTitle.shortcut} ref={(el) => { recorder = el; focusSoon(el) }}>
                  <Show when={combo()} fallback={<span class="muted">waiting for keys…</span>}>
                    <For each={caps(combo())}>{(k) => <span class="kcap">{k}</span>}</For>
                  </Show>
                </div>
              </Show>
            </div>
            <footer>
              <button class="btn quiet" onClick={() => setAsk(null)}><Icon name="back" />Back</button>
              <span style={{ flex: 1 }} />
              <button class="btn" onClick={finishAsk}><Icon name="check" />Use this</button>
            </footer>
          </>
        }
      >
        <input ref={(el) => { search = el; focusSoon(el) }} class="field search" placeholder="Search actions" aria-label="Search actions" value={query()} onInput={(e) => { setQuery(e.currentTarget.value); setHi(0) }} />
        <div class="list" ref={list}>
          <For each={groups()} fallback={<div class="group">Nothing by that name.</div>}>
            {(g) => (
              <>
                <div class="group">{g.name}</div>
                <For each={g.items}>
                  {(c) => {
                    const index = () => choices().indexOf(c)
                    return (
                      <button class={`choice${hi() === index() ? ' hi' : ''}${same(c.value, props.current) ? ' cur' : ''}`} onMouseEnter={() => setHi(index())} onClick={() => choose(c)}>
                        <Icon name={c.icon} />
                        <span>{c.label}</span>
                        <small>{c.hint ?? ''}</small>
                      </button>
                    )
                  }}
                </For>
              </>
            )}
          </For>
        </div>
        <footer>
          <Show when={props.onReset && props.builtinName}>
            <button class="btn quiet" onClick={() => props.onReset!()}><Icon name="reset" />Back to built in: {props.builtinName}</button>
          </Show>
          <span style={{ flex: 1 }} />
          <button class="btn quiet" onClick={props.onClose}>Close</button>
        </footer>
      </Show>
    </Sheet>
  )
}
