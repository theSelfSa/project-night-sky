// Small pictures of wallpapers, and questions to the background app about them.
import { Show, createResource } from 'solid-js'
import { api } from '../api'
import { Mark } from '../components/Mark'
import { say } from '../components/ui'

// A picture read once stays while the window is open.
const read = new Map<string, Promise<string>>()
export const small = (path: string) => {
  let url = read.get(path)
  if (!url) {
    url = api.wallPreview(path).then((u) => u ?? '').catch(() => '')
    read.set(path, url)
  }
  return url
}

/** A wallpaper's small picture (a video's still), or a mark until there is one. */
export function Thumb(props: { path?: string | null; alt?: string; class?: string }) {
  const [url] = createResource(() => props.path || null, small)
  return (
    <span class={`thumb ${props.class ?? ''}`}>
      <Show when={url()} fallback={<Mark name="wall" size={18} />}><img src={url()!} alt={props.alt ?? ''} /></Show>
    </span>
  )
}

/** Asks about wallpapers. Says what went wrong, or that it's done. */
export async function wall(request: Record<string, unknown>, said?: string): Promise<any> {
  try {
    const answer = (await api.wallpaper(request)) ?? {}
    if (answer.ok === false) {
      say(String(answer.error ?? "That didn't work"), true)
      return null
    }
    if (said) say(said)
    return answer
  } catch (e) {
    say(String(e), true)
    return null
  }
}

/** How long ago, in words. */
export function ago(seconds: number | undefined): string {
  if (!seconds) return ''
  const s = Math.max(0, Date.now() / 1000 - seconds)
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.round(s / 60)} min ago`
  if (s < 86_400) return `${Math.round(s / 3600)} h ago`
  const days = Math.round(s / 86_400)
  return days === 1 ? 'yesterday' : `${days} days ago`
}
