// A part's look on its own page: what it is, and the way to change it, which
// is the same place for every part.
import { For } from 'solid-js'
import { Select } from '../components/ui'
import { go } from '../go'
import { changeLook, fontNames, partWords, setScope, wornBy, type PartId, type Scope } from '../own'
import type { PartProps } from './index'

export function OwnLook(props: PartProps) {
  const part = props.s.id.split('.').pop() as PartId
  const open = () => {
    setScope(part)
    void go({ page: 'themes', id: 'look.parts' })
  }
  return (
    <>
      <span class="quiet-word">{partWords(part)}</span>
      <button class="btn" onClick={open}>Change its look</button>
    </>
  )
}

/** The font of everything, or of one part. */
export const FontFor = (props: { of: Scope }) => (
  <Select label="Font" class="field pick" value={(fontNames(), wornBy(props.of).font ?? '')} onChange={(v) => void changeLook(props.of, { font: v || null }, `Font: ${v || "the theme's"}`)}>
    <option value="">The theme's</option>
    <For each={fontNames()}>{(f) => <option value={f} style={{ 'font-family': `'${f}'` }}>{f}</option>}</For>
  </Select>
)
