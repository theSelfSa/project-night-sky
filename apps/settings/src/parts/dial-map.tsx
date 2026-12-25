// What every control on the dial does, per kind of app. Click a control (or press it on
// the dial) to change it; changes save at once.
import { Show, createMemo, createSignal } from 'solid-js'
import { api, type Value } from '../api'
import DialArt from '../components/DialArt'
import Picker from '../components/Picker'
import { Icon, Seg } from '../components/ui'
import { CONTEXT_HINTS, CONTEXT_ICONS, CONTROL_NAMES, isTurn, mappingName } from '../model'
import { flash, selected, setSelected } from '../hands'
import { make, model, startsWhen } from '../store'

const [context, setContext] = createSignal('video')

export function DialMap() {
  // The control being changed: the dial can move the selection while the sheet is open.
  const [picking, setPicking] = createSignal<{ context: string; control: string } | null>(null)
  const pick = (control: string) => setPicking({ context: ctx().key, control })
  const ctx = createMemo(() => model().contexts.find((c) => c.key === context()) ?? model().contexts[0])
  const current = createMemo(() => ctx().controls.find((c) => c.control === (picking()?.control ?? selected())))

  const save = async (value: Value | null) => {
    const at = picking() ?? { context: ctx().key, control: selected() }
    const said = `${CONTROL_NAMES[at.control]} in ${ctx().name}: ${value === null ? 'back to built in' : mappingName(value)}`
    if (await make((what) => api.setControl(at.context, at.control, value, what), said, startsWhen())) setPicking(null)
  }
  const builtinName = () => {
    const b = current()?.builtin
    if (!b) return ''
    if (typeof b === 'string') return b.startsWith('@') ? b.slice(1).replace('_', ' ') : b
    return b.label ?? b.do ?? ''
  }

  return (
    <>
      <div class="bar">
        <Seg items={model().contexts.map((c) => ({ value: c.key, label: c.name, icon: CONTEXT_ICONS[c.key] }))} value={context()} onChange={setContext} />
        <span class="muted">{CONTEXT_HINTS[context()]}</span>
      </div>
      <div class="dialpage">
        <div class="stage">
          <DialArt controls={ctx().controls} selected={selected()} flash={flash()} onSelect={(c) => { setSelected(c); pick(c) }} />
        </div>
        <div class="dialside">
          <Show when={current()}>
            <div class="rules">
              <div style={{ display: 'flex', 'align-items': 'center', gap: '12px' }}>
                <Icon name={current()!.icon || 'dial'} style={{ 'font-size': '22px' }} />
                <div style={{ flex: 1 }}>
                  <div class="muted" style={{ 'font-size': '12px' }}>{CONTROL_NAMES[selected()]} · {ctx().name}</div>
                  <div style={{ font: '600 20px var(--body)' }}>{current()!.label}</div>
                </div>
                <span class={`badge${current()!.custom ? ' mine' : ''}`}>{current()!.custom ? 'Yours' : 'Built in'}</span>
              </div>
              <div style={{ display: 'flex', gap: '8px', 'margin-top': '14px' }}>
                <button class="btn" onClick={() => pick(selected())}><Icon name="edit" />Change</button>
                <Show when={current()!.custom}><button class="btn quiet" onClick={() => save(null)}><Icon name="reset" />Back to built in</button></Show>
              </div>
            </div>
          </Show>
          <div class="rules">
            <h3>How it works</h3>
            <div class="rule"><Icon name="volume" /><div><b>The knob is your sound.</b><br /><span>Turn for volume, click to play or pause, everywhere.</span></div></div>
            <div class="rule"><Icon name="next" /><div><b>Top: previous · main · next</b><br /><span>Tracks, videos or tabs. The middle does the main thing.</span></div></div>
            <div class="rule"><Icon name="rewind" /><div><b>Upper sides: back · forward</b><br /><span>10 seconds, a page, or undo and redo.</span></div></div>
            <div class="rule"><Icon name="wheel" /><div><b>Lower sides: the wheels</b><br /><span>Hold, turn, let go. Left is Windows, right is the app.</span></div></div>
          </div>
        </div>
      </div>
      <Show when={picking() && current()}>
        <Picker
          title={`${CONTROL_NAMES[selected()]} in ${ctx().name}`}
          subtitle={isTurn(selected()) ? 'What the knob changes while you turn it' : 'What happens when you press it'}
          turn={isTurn(selected())}
          current={current()!.value}
          builtin={current()!.builtin}
          builtinName={current()!.custom ? builtinName() : ''}
          onPick={save}
          onReset={() => save(null)}
          onClose={() => setPicking(null)}
        />
      </Show>
    </>
  )
}
