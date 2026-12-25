// A mod's settings page, built from its schema: one row per field, the control
// chosen by the field's type, show-if applied live. Saving is the caller's,
// which checks each value in Rust before it's written.
import { For, Match, Show, Switch } from 'solid-js'
import { appFits, colourFits, fitNumber, valueOf, visible, type Field, type Values } from '../modschema'
import { Icon, NumberBox, Row, Seg, Select, TextBox, Toggle, follows, say } from './ui'

type Props = {
  fields: Field[]
  /** Every value, defaults filled in, as Project Night Sky reads them. */
  values: Values
  /** Only what was changed: those rows get a Reset. */
  stored: Values
  onSave: (key: string, value: unknown) => void
  onReset: (key: string) => void
  pickPath: (folder: boolean) => Promise<string | null>
}

export default function SchemaForm(props: Props) {
  const value = (f: Field) => valueOf(props.fields, f.key, props.values)
  const shown = (f: Field) => visible(props.fields, f.key, props.values)
  const reset = (f: Field) => (
    <Show when={f.key in props.stored}>
      <button class="btn quiet" title="Back to the mod's own value" onClick={() => props.onReset(f.key)}><Icon name="reset" />Reset</button>
    </Show>
  )
  return (
    <For each={props.fields}>
      {(f) => (
        <Show when={shown(f)}>
          <Switch>
            <Match when={f.type === 'heading'}>
              <div class="form-head"><h3>{f.label}</h3><Show when={f.help}><p class="help">{f.help}</p></Show></div>
            </Match>
            <Match when={f.type !== 'heading' && f}>
              <Row title={f.label} sub={f.help || undefined} wide={f.type === 'app_list' || (f.type === 'text' && f.multiline)}>
                <Control field={f} value={value(f)} onSave={(v) => props.onSave(f.key, v)} pickPath={props.pickPath} />
                {reset(f)}
              </Row>
            </Match>
          </Switch>
        </Show>
      )}
    </For>
  )
}

function Control(props: { field: Field; value: unknown; onSave: (v: unknown) => void; pickPath: (folder: boolean) => Promise<string | null> }) {
  const f = props.field
  switch (f.type) {
    case 'bool':
      return <Toggle on={props.value === true} label={f.label} onChange={props.onSave} />
    case 'number':
      return (
        <span class="inline">
          <NumberBox value={Number(props.value)} min={f.min} max={f.max} step={f.step ?? undefined} style={{ width: '96px' }} onSave={(n) => {
            const { kept, note } = fitNumber(f, n)
            if (note) say(note)
            props.onSave(kept)
          }} />
          <Show when={f.unit}><span class="muted">{f.unit}</span></Show>
        </span>
      )
    case 'choice':
      return f.options.length <= 3
        ? <Seg items={f.options} value={String(props.value)} onChange={props.onSave} />
        : (
          <Select value={props.value} onChange={props.onSave}>
            <For each={f.options}>{(o) => <option value={o.value}>{o.label}</option>}</For>
          </Select>
        )
    case 'text':
      return f.multiline
        ? <textarea class="field" rows={4} maxLength={f.max_length} placeholder={f.placeholder} value={String(props.value ?? '')} onChange={(e) => props.onSave(e.currentTarget.value)} />
        : <TextBox value={String(props.value ?? '')} placeholder={f.placeholder} onSave={props.onSave} />
    case 'colour': {
      const hex = () => String(props.value ?? '#000000')
      return (
        <span class="inline">
          {/* The picker sets the colour; what's see-through is kept. */}
          <input ref={follows(() => hex().slice(0, 7).toLowerCase())} type="color" class="swatch" aria-label="Pick a colour" value={hex().slice(0, 7)} onChange={(e) => props.onSave(e.currentTarget.value.toUpperCase() + (f.alpha ? hex().slice(7, 9) || 'FF' : ''))} />
          <TextBox value={hex()} placeholder={f.alpha ? '#RRGGBBAA' : '#RRGGBB'} style={{ width: '110px' }} onSave={(t) => {
            if (colourFits(f, t.trim())) props.onSave(t.trim().toUpperCase())
            else say(`A colour like ${f.alpha ? '#3A2323C0' : '#3A2323'}`, true)
          }} />
        </span>
      )
    }
    case 'hotkey':
      return <TextBox value={String(props.value ?? '')} placeholder="ctrl+alt+m" style={{ width: '160px' }} onSave={(t) => props.onSave(t.trim().toLowerCase())} />
    case 'app_list': {
      const apps = () => (Array.isArray(props.value) ? (props.value as string[]) : [])
      return (
        <div class="inline wrap">
          <For each={apps()}>
            {(app) => (
              <span class="badge">
                {app}
                <button class="btn quiet" aria-label={`Take ${app} off`} onClick={() => props.onSave(apps().filter((a) => a !== app))}><Icon name="x" /></button>
              </span>
            )}
          </For>
          <Show when={apps().length < f.max}>
            <TextBox value="" placeholder="Add a program, like code.exe" style={{ width: '30ch' }} onSave={(t) => {
              const name = t.trim()
              if (!name) return
              if (!appFits(name)) return say(`${name} isn't a program's file name, like code.exe`, true)
              if (!apps().some((a) => a.toLowerCase() === name.toLowerCase())) props.onSave([...apps(), name])
            }} />
          </Show>
        </div>
      )
    }
    case 'file':
      return (
        <span class="inline">
          <TextBox value={String(props.value ?? '')} placeholder={f.folder ? 'A folder' : f.extensions.length ? `A .${f.extensions.join(', .')} file` : 'A file'} onSave={props.onSave} />
          <button class="btn quiet" onClick={async () => { const p = await props.pickPath(f.folder); if (p) props.onSave(p) }}><Icon name="folder" />Choose</button>
        </span>
      )
    default:
      return null
  }
}
