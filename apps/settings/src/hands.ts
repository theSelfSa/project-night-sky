// What the dial just did, for the pages that show it.
import { createSignal } from 'solid-js'

/** The control on the dial's page that's chosen, by a click or a press on the dial. */
export const [selected, setSelected] = createSignal('top_middle')
/** A press seen on the dial: lights that control. */
export const [flash, setFlash] = createSignal<{ control: string; at: number } | null>(null)
/** Something was pressed or turned since this was last set false. */
export const [pressed, setPressed] = createSignal(false)
