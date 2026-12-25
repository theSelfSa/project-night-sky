// Project Night Sky's lock screen: on or off, which designs take turns, and trying one.
import { For, Show, createEffect, createResource, createSignal, on as after, onCleanup, onMount } from 'solid-js'
import { api } from '../api'
import { Mark } from '../components/Mark'
import { Seg, Toggle, say } from '../components/ui'
import { DESIGNS, chosen, clicked, picked, says, standing, type LockModel } from '../lock'
import { askLock, change, lockState, model, save, setLockState, takeModel } from '../store'

const pictures = import.meta.glob<string>('../lock/*.jpg', { eager: true, query: '?url', import: 'default' })

const FROM = [
  { value: 'theme' as const, label: 'Match my theme' },
  { value: 'picks' as const, label: 'My picks' },
  { value: 'all' as const, label: 'All of them' },
]
const EVERY = [
  { value: 'lock' as const, label: 'Every lock' },
  { value: 'day' as const, label: 'Every day' },
]

const lock = () => model().lock as LockModel
const [busy, setBusy] = createSignal(false)

export function LockOn() {
  onMount(askLock)
  const turn = async (to: boolean) => {
    if (busy()) return
    setBusy(true)
    say('Windows will ask for permission')
    try {
      const r = await api.lockSet(to)
      takeModel(r.model)
      setLockState(r.state)
      if (r.model.note) say(r.model.note, true)
      else say(to ? 'On from the next time you lock' : 'Off, and your lock screen picture is back')
    } catch (e) {
      say(String(e), true)
      void askLock()
    }
    setBusy(false)
  }
  return <Toggle label="Project Night Sky's lock screen" busy={busy()} on={lock().on} onChange={turn} />
}

const tryIt = async (id?: string) => {
  setBusy(true)
  try {
    await api.lockTry(id ?? null)
  } catch (e) {
    say(String(e), true)
  }
  setBusy(false)
}
export const LockTry = () => <button class="btn" disabled={busy()} onClick={() => tryIt()}>Try it</button>
export const LockHead = LockTry

const from = async (v: LockModel['designs'], theme?: string) => {
  // Your picks begin with the one you have.
  const begin = v === 'picks' && lock().picks.length === 0 && theme
  await save([...(begin ? [[['lock', 'picks'], [theme]] as [string[], unknown]] : []), [['lock', 'designs'], v === 'theme' ? null : v]], `Lock screen, designs: ${FROM.find((f) => f.value === v)!.label.toLowerCase()}`)
}
export const LockFrom = () => <Seg label="Designs" items={FROM} value={lock().designs} onChange={(v) => void from(v)} />
export const LockChange = () => <Seg label="A new one" items={EVERY} value={lock().change} onChange={(v) => void change('lock.change', v)} />
export const LockDesigns = () => <LockHero />

/** The designs, and which of them take turns. */
export function LockHero() {
  const [there, { refetch: ask }] = createResource(() => api.lock({ do: 'status' }).catch(() => null))
  const [themes] = createResource(() => api.themeList().catch(() => null))
  onMount(askLock)
  const theme = () => {
    const name = themes()?.themes.find((t) => t.id === model().appearance?.theme)?.name
    const design = there()?.theme_design as string | undefined
    return name && design ? { name, design } : null
  }
  const inUse = () => chosen(lock(), theme()?.design ?? null)

  // The one Project Night Sky has ready for the next lock. Asked again after a change,
  // until it's one of those in use, and when the window is looked at again.
  const [next, setNext] = createSignal<string | null>(null)
  let asking = 0
  // What a click asked for: marked at once, and waited for.
  let wanted: string | null = null
  const follow = async () => {
    const me = ++asking
    for (let i = 0; i < 12 && me === asking; i++) {
      await new Promise((r) => setTimeout(r, i === 0 ? 150 : 300))
      const s = await api.lock({ do: 'status' }).catch(() => null)
      if (me !== asking) return
      const design = (s?.design as string | null | undefined) ?? null
      if (!design || s?.waiting || !inUse().includes(design) || (wanted && design !== wanted && i < 11)) continue
      wanted = null
      return setNext(design)
    }
    if (me === asking) setNext(null)
  }
  createEffect(after(() => JSON.stringify([lock(), model().appearance?.theme, theme()?.design]), () => void (lock().on ? follow() : setNext(null))))
  const again = () => {
    void ask()
    if (lock().on) void follow()
  }
  onMount(() => window.addEventListener('focus', again))
  onCleanup(() => {
    asking++
    window.removeEventListener('focus', again)
  })
  const pick = async (id: string) => {
    const picks = clicked(lock(), id)
    if (!picks) return say('At least one stays', true)
    wanted = picks.includes(id) ? id : null
    if (wanted) setNext(id)
    await save([[['lock', 'picks'], picks], [['lock', 'designs'], 'picks']], `Lock screen: ${picked(lock().on, picks, id)}`)
  }
  return (
    <div class="lock-hero">
      <Show when={lock().on && lockState() && lockState() !== 'on'}><p class="notice">{standing(true, lockState())}.</p></Show>
      <Show when={lock().on && there()?.picture_mode === false}>
        <p class="notice">Windows shows Spotlight or a slideshow on its own lock screen, so the sign-in page keeps that picture. Set Windows' lock screen to Picture for the same one on both.</p>
      </Show>
      <div class="bar">
        <span data-id="lock.designs"><Seg label="Designs" items={FROM} value={lock().designs} onChange={(v) => void from(v, theme()?.design)} /></span>
        <span class="gap" />
        <span class="lk-when" data-id="lock.change">
          <span>{inUse().length < 2 ? 'One design, so it stays' : 'A new one'}</span>
          <fieldset class="ctl-box" disabled={inUse().length < 2}><LockChange /></fieldset>
        </span>
      </div>
      <div class="lk-grid" data-id="lock.picks" role="group" aria-label="Designs">
        <For each={DESIGNS}>
          {(d) => (
            <div class="lk" classList={{ on: inUse().includes(d.id) }}>
              <button class="lk-pick" aria-pressed={inUse().includes(d.id)} title={`Goes with ${d.for}`} onClick={() => pick(d.id)}>
                <span class="lk-frame">
                  <img src={pictures[`../lock/${d.id}.jpg`]} alt="" decoding="async" />
                  <Show when={inUse().includes(d.id)}><span class="ticked"><Mark name="tick" size={14} weight={2.6} /></span></Show>
                  <Show when={lock().on && inUse().length > 1 && next() === d.id}><span class="lk-next">Next</span></Show>
                </span>
                <span class="lk-name">{d.name}</span>
              </button>
              <button class="btn small lk-try" aria-label={`Try ${d.name}`} disabled={busy()} onClick={() => tryIt(d.id)}>Try</button>
            </div>
          )}
        </For>
      </div>
      <p class="after-note" role="status">{says(lock(), theme())}</p>
    </div>
  )
}
