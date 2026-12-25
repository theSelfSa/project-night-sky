// Reading something again, only while this window is in front of you.
import { onCleanup, onMount } from 'solid-js'

/** Now, each time the window comes to the front, and every so often while it's
 * there: for what nothing tells this window about. */
export function whileInFront(read: () => unknown, every?: number) {
  let timer: number | undefined
  const start = () => {
    clearInterval(timer)
    void read()
    if (every) timer = window.setInterval(() => document.hasFocus() && void read(), every)
  }
  const stop = () => clearInterval(timer)
  onMount(() => {
    start()
    window.addEventListener('focus', start)
    window.addEventListener('blur', stop)
  })
  onCleanup(() => {
    stop()
    window.removeEventListener('focus', start)
    window.removeEventListener('blur', stop)
  })
}
