// A picture of a widget or a desktop on the wallpaper that's there now, drawn
// by Project Night Sky once it's looked at, and again when what it shows has changed.
import { Show, createEffect, createSignal, onCleanup, onMount } from 'solid-js'
import './widgets.css'
import { here, picture, type Of } from './live'

export function Shot(props: { of: Of; shape: number; depends?: string }) {
  let box: HTMLSpanElement | undefined
  const [seen, setSeen] = createSignal(false)
  const [src, setSrc] = createSignal<string | null>(null)
  onMount(() => {
    const eye = new IntersectionObserver((e) => setSeen(e[e.length - 1].isIntersecting), { rootMargin: '120px' })
    eye.observe(box!)
    onCleanup(() => eye.disconnect())
  })
  let wait: number | undefined
  let latest = ''
  createEffect(() => {
    const key = `${here()?.screen} ${here()?.read} ${JSON.stringify(here()?.shared)} ${props.depends ?? ''}`
    const of = { ...props.of }
    if (!seen() || !here()) return
    const width = Math.round(box!.clientWidth * devicePixelRatio)
    if (!width) return
    latest = key
    clearTimeout(wait)
    // Once the hand rests: a slider passes through many.
    wait = window.setTimeout(() => {
      void picture(of, width, Math.round(width / props.shape), key, () => seen() && latest === key).then((p) => { if (p && latest === key) setSrc(p) })
    }, src() ? 260 : 0)
  })
  onCleanup(() => clearTimeout(wait))
  return <span ref={box} class="wg-shot" style={{ 'aspect-ratio': String(props.shape) }}><Show when={src()}><img src={src()!} alt="" draggable={false} /></Show></span>
}
