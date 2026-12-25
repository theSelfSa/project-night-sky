// Keep or go back, while a look is being tried: on every page, so the whole
// desktop can be looked at first.
import { Show } from 'solid-js'
import type { Model } from '../api'
import { endLook, keepLook, trial } from '../look'

export default function LookBar(props: { onModel: (m: Model) => void }) {
  return (
    <Show when={trial()}>
      {(t) => (
        <div class="look-bar" role="region" aria-label="Keep this look?">
          <span role="status">Keep {t().name}?</span>
          <small aria-hidden="true">Goes back in {t().left} s</small>
          <button class="btn quiet" onClick={endLook}>Go back</button>
          <button class="btn" onClick={() => keepLook(props.onModel)}>Keep</button>
        </div>
      )}
    </Show>
  )
}
