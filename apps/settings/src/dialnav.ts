// Moving around Settings with the dial: turning moves the highlight, a click
// chooses, and the top middle key goes back. A slider, a number or a list locks
// on with a click, then turning changes it, the same as in the dock's panels.

const REACHABLE = 'button, a[href], input, select, textarea, [role="button"], [role="switch"], [tabindex="0"]'
const CHANGES = 'input[type="range"], input[type="number"], select'

let locked: HTMLElement | null = null

/** Where the highlight can go: the open sheet, or everything else. */
function reachable(): HTMLElement[] {
  const sheets = document.querySelectorAll<HTMLElement>('[role="dialog"]')
  const scope = sheets.length ? sheets[sheets.length - 1] : document.body
  return [...scope.querySelectorAll<HTMLElement>(REACHABLE)].filter((el) => {
    if (el.matches(':disabled') || el.closest('[hidden], [inert]') || el.tabIndex < 0) return false
    const box = el.getBoundingClientRect()
    return box.width > 0 && box.height > 0
  })
}

function lock(el: HTMLElement | null) {
  locked?.classList.remove('dial-locked')
  locked = el
  el?.classList.add('dial-locked')
}

function changed(el: HTMLElement) {
  el.dispatchEvent(new Event('input', { bubbles: true }))
  el.dispatchEvent(new Event('change', { bubbles: true }))
}

function adjust(el: HTMLElement, right: boolean) {
  if (el instanceof HTMLSelectElement) {
    const next = el.selectedIndex + (right ? 1 : -1)
    if (next < 0 || next >= el.options.length) return
    el.selectedIndex = next
  } else if (el instanceof HTMLInputElement) {
    if (right) el.stepUp()
    else el.stepDown()
  }
  changed(el)
}

function show(el: HTMLElement) {
  document.body.classList.add('dial-nav')
  el.focus({ preventScroll: true })
  el.scrollIntoView({ block: 'nearest' })
}

export function turn(right: boolean) {
  if (locked?.isConnected) {
    adjust(locked, right)
    return
  }
  lock(null)
  const all = reachable()
  if (!all.length) return
  const at = all.indexOf(document.activeElement as HTMLElement)
  show(all[nextAt(at, right, all.length)])
}

export function click() {
  const el = document.activeElement as HTMLElement | null
  if (!el || el === document.body) return
  if (el.matches(CHANGES)) lock(locked === el ? null : el)
  else el.click()
}

export type Back = 'unlock' | 'close' | 'up' | 'rail' | null
/** What the top middle key does, the nearest thing first: lets go of a slider,
 * closes a sheet, leaves a page that's inside another, or goes to the rail. */
export const backStep = (now: { locked: boolean; sheet: boolean; inside: boolean; inPage: boolean }): Back =>
  now.locked ? 'unlock' : now.sheet ? 'close' : now.inside ? 'up' : now.inPage ? 'rail' : null

/** Where the highlight goes next, round the ends. */
export const nextAt = (at: number, right: boolean, count: number) => (at < 0 ? (right ? 0 : count - 1) : (at + (right ? 1 : -1) + count) % count)

/** The top middle key. `inside`: on a page inside another, which `up` leaves.
 * False when there was nothing to go back from. */
export function back(inside: boolean, up: () => boolean): boolean {
  const step = backStep({ locked: !!locked, sheet: !!document.querySelector('[role="dialog"]'), inside, inPage: !!document.querySelector('.page')?.contains(document.activeElement) })
  if (step === 'unlock') lock(null)
  else if (step === 'close') window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', code: 'Escape', bubbles: true }))
  else if (step === 'up') {
    document.body.classList.add('dial-nav')
    return up()
  } else if (step === 'rail') {
    const rail = document.querySelector<HTMLElement>('.nav.on')
    if (rail) show(rail)
  }
  return step !== null
}

/** Pressing and turning scrolls the page, for reading. */
export function scroll(right: boolean) {
  document.querySelector('.page')?.scrollBy({ top: right ? 120 : -120 })
}

/** The mouse and keyboard take over as soon as they're used. */
export function follow() {
  const quiet = () => {
    document.body.classList.remove('dial-nav')
    lock(null)
  }
  window.addEventListener('pointerdown', quiet)
  window.addEventListener('keydown', quiet)
  return () => {
    window.removeEventListener('pointerdown', quiet)
    window.removeEventListener('keydown', quiet)
  }
}
