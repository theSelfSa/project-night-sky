// How every sheet behaves: it sits above the page, keeps the keyboard inside,
// closes with Esc or a click outside, and gives focus back to what opened it.
// Also the sheet that asks a yes or no question.
import { For, Show, createSignal, onCleanup, onMount, type JSX } from 'solid-js'
import { Portal } from 'solid-js/web'

const FOCUSABLE = 'button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'

/** Open sheets, the newest last: only that one hears the keyboard. */
const open: HTMLElement[] = []

/** For things inserted after the page loaded, which the autofocus attribute skips. */
export const focusSoon = (el: HTMLElement) => {
  requestAnimationFrame(() => el.focus())
}

type Props = {
  label: string
  onClose: () => void
  /** Room for a long list side by side. */
  wide?: boolean
  class?: string
  /** Sees every key first; returns true when it dealt with it. */
  onKey?: (e: KeyboardEvent) => boolean | void
  children: JSX.Element
}

export function Sheet(props: Props) {
  let box: HTMLDivElement | undefined
  const opener = document.activeElement as HTMLElement | null

  const stayInside = (e: KeyboardEvent) => {
    if (!box) return
    const items = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)]
    const at = document.activeElement as HTMLElement | null
    const first = items[0] ?? box
    const last = items[items.length - 1] ?? box
    if (!at || !box.contains(at)) {
      e.preventDefault()
      first.focus()
    } else if (e.shiftKey && (at === first || at === box)) {
      e.preventDefault()
      last.focus()
    } else if (!e.shiftKey && at === last) {
      e.preventDefault()
      first.focus()
    }
  }
  const key = (e: KeyboardEvent) => {
    if (!box || open[open.length - 1] !== box) return
    if (props.onKey?.(e)) return
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      props.onClose()
    } else if (e.key === 'Tab') {
      stayInside(e)
    }
  }

  onMount(() => {
    if (box) open.push(box)
    window.addEventListener('keydown', key, true)
    requestAnimationFrame(() => {
      if (!box || box.contains(document.activeElement)) return
      ;(box.querySelector<HTMLElement>('[data-first]') ?? box.querySelector<HTMLElement>(FOCUSABLE) ?? box).focus()
    })
  })
  onCleanup(() => {
    if (box) open.splice(open.indexOf(box), 1)
    window.removeEventListener('keydown', key, true)
    // A click shows no focus ring here; only the keyboard's way back does.
    if (opener?.isConnected) opener.focus({ preventScroll: true })
  })

  return (
    <Portal>
      <div class="scrim" onClick={(e) => e.target === e.currentTarget && props.onClose()}>
        <div ref={box} class={`sheet${props.wide ? ' wide' : ''} ${props.class ?? ''}`} role="dialog" aria-modal="true" aria-label={props.label} tabindex="-1">
          {props.children}
        </div>
      </div>
    </Portal>
  )
}

type Question = {
  title: string
  body?: string
  /** Shown exactly, one a line: commands, paths. */
  lines?: string[]
  yes: string
  no: string
}

const [asked, setAsked] = createSignal<(Question & { answer: (yes: boolean) => void }) | null>(null)

/** Asks in a sheet; true when the answer is `yes`. Esc or a click outside means `no`. */
export function ask(question: Question) {
  return new Promise<boolean>((resolve) => {
    asked()?.answer(false)
    setAsked({
      ...question,
      answer: (yes) => {
        setAsked(null)
        resolve(yes)
      },
    })
  })
}

export function Asks() {
  return (
    <Show when={asked()} keyed>
      {(q) => (
        <Sheet label={q.title} onClose={() => q.answer(false)}>
          <header>
            <div class="t">{q.title}</div>
            <Show when={q.body}><div class="s">{q.body}</div></Show>
          </header>
          <Show when={q.lines?.length}>
            <div class="ask-lines"><For each={q.lines}>{(line) => <div>{line}</div>}</For></div>
          </Show>
          <footer>
            <span style={{ flex: 1 }} />
            <button class="btn quiet" data-first onClick={() => q.answer(false)}>{q.no}</button>
            <button class="btn" onClick={() => q.answer(true)}>{q.yes}</button>
          </footer>
        </Sheet>
      )}
    </Show>
  )
}
