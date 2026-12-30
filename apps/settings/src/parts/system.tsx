// Sound's checks, connections, Project Night Sky itself, changes and backup, and help.
import { For, Show, createSignal, onMount } from 'solid-js'
import { api } from '../api'
import { Chips, Choice } from '../components/fields'
import { Mark } from '../components/Mark'
import { ask } from '../components/Sheet'
import { FileButton, TextBox, Toggle, copy, say, sayPath, undoable } from '../components/ui'
import { whileInFront } from '../front'
import { go } from '../go'
import { changeWords, pageName, whenWords } from '../history'
import { PAGES, nameOf, setting, settingsOn, valueWords } from '../list'
import { lookForProblems, problems, startNightSky } from '../problems'
import { change, changes, get, hasDial, isChanged, keysOf, goingBack, model, putAllBack, putBack, refreshStatus, status, takeModel, tell, undoNamed, usual } from '../store'
import { setWelcoming } from '../welcome'

const fail = (e: unknown) => say(String(e), true)

// ---- sound

export function CheckAudio() {
  const [said, setSaid] = createSignal('')
  const [busy, setBusy] = createSignal(false)
  const tool = async (what: 'check' | 'repair' | 'test') => {
    setBusy(true)
    try {
      setSaid((await api.audioTool(what)).replace('nightsky audio repair fixes it', 'Repair fixes it').replace('nightsky audio check says why', 'Check says why'))
    } catch (e) {
      fail(e)
    }
    setBusy(false)
  }
  return (
    <>
      <Show when={said()}><span class="report can-copy" role="status">{said()}</span></Show>
      <button class="btn" disabled={busy()} onClick={() => tool('check')}>Check</button>
      <button class="btn quiet" disabled={busy()} onClick={() => tool('test')}>Play a test</button>
      <Show when={said().includes('Repair fixes it')}><button class="btn primary" disabled={busy()} onClick={() => tool('repair')}>Repair</button></Show>
    </>
  )
}

export function FullVolume() {
  const [on, setOn] = createSignal(false)
  onMount(() => api.fullVolumeInCalls().then((v) => setOn(!!v)).catch(() => {}))
  const set = async (v: boolean) => {
    try {
      await api.setFullVolumeInCalls(v)
      setOn(v)
      undoable(`Keep full volume during calls: ${v ? 'on' : 'off'}`, async () => { await api.setFullVolumeInCalls(!v); setOn(!v) })
    } catch (e) {
      fail(e)
    }
  }
  return <Toggle on={on()} onChange={set} />
}

export function SoundPack() {
  const set = async (pack: string) => { if (await change('sounds.pack', pack) && pack) void hear() }
  const hear = () => api.ipc({ op: 'look', do: 'sound' }).catch(() => {})
  return (
    <>
      <Show when={get('sounds.pack')}><button class="btn small quiet" onClick={hear}>Hear it</button></Show>
      <Choice options={[['', 'None'], ['glass', 'Glass'], ['wood', 'Wood'], ['console', 'Console']]} value={get('sounds.pack') ?? ''} onChange={set} />
    </>
  )
}

// ---- connections

export function ObsPassword() {
  const [saved, setSaved] = createSignal(false)
  onMount(() => api.obsPasswordSaved().then((s) => setSaved(!!s)).catch(() => {}))
  const set = async (password: string) => {
    try {
      takeModel(await api.setObsPassword(password))
      setSaved(password !== '')
      say(password ? 'Password saved' : 'Password forgotten')
    } catch (e) {
      fail(e)
    }
  }
  return (
    <>
      <TextBox type="password" placeholder={saved() ? 'Saved' : 'Password'} value="" onSave={(t) => t && set(t)} />
      <Show when={saved()}><button class="btn small quiet" onClick={() => set('')}>Forget it</button></Show>
    </>
  )
}

export function Govee() {
  const ips = () => (get('integrations.govee.ips') ?? []) as string[]
  const add = (text: string) => {
    const lights = text.split(/[,\s]+/).filter(Boolean)
    const wrong = lights.find((ip) => !/^\d{1,3}(\.\d{1,3}){3}$/.test(ip))
    if (wrong) return say(`${wrong} isn't a light's address. It looks like 192.168.1.20`, true)
    if (lights.length) void change('integrations.govee.ips', [...new Set([...ips(), ...lights])])
  }
  return (
    <Chips items={ips()} onRemove={(ip) => void change('integrations.govee.ips', ips().filter((i) => i !== ip))}>
      <TextBox label="Add a light's address" placeholder="192.168.1.20" value="" onSave={add} />
    </Chips>
  )
}

// nightsky isn't on your PATH, so the hook names the program in full.
const codingHook = async () => {
  const command = JSON.stringify(`"${await api.nightskyPath()}" hook claude`)
  const events = ['UserPromptSubmit', 'PreToolUse', 'PostToolUse', 'PostToolUseFailure', 'Notification', 'PermissionRequest', 'Stop', 'StopFailure', 'SessionEnd']
  return `"hooks": {\n${events.map((e) => `  "${e}": [{ "hooks": [{ "type": "command", "command": ${command} }] }]`).join(',\n')}\n}`
}
// Long commands in PowerShell, said on the island when they end.
const powerShellHook = async () => {
  const exe = (await api.nightskyPath()).replace(/'/g, "''")
  return [
    '# Project Night Sky: a command that took 10 seconds or more says done or failed on the island.',
    "# It reads PowerShell's own history, so your history settings stay as they are,",
    '# and gives your prompt $? and $LASTEXITCODE back as they were.',
    `$global:NightSkyExe = '${exe}'`,
    'if (-not $global:NightSkyPrompt) { $global:NightSkyPrompt = $function:prompt }',
    'function global:prompt {',
    '  $ok = $?',
    '  $code = $global:LASTEXITCODE',
    '  $last = Get-History -Count 1',
    '  if ($last -and $last.Id -ne $global:NightSkySeen) {',
    '    $global:NightSkySeen = $last.Id',
    '    $secs = ($last.EndExecutionTime - $last.StartExecutionTime).TotalSeconds',
    '    if ($secs -ge 10 -and (Test-Path $global:NightSkyExe)) {',
    '      $id = "ps-$PID"',
    '      # The command and its first word only: what follows can be a password.',
    "      $title = ((($last.CommandLine -split '\\s+', 3) | Select-Object -First 2) -join ' ').Trim()",
    "      & $global:NightSkyExe activity set $id --title $title --kind session --icon code --detail 'PowerShell' | Out-Null",
    "      if ($ok) { & $global:NightSkyExe activity end $id --detail ('Done in {0:n0}s' -f $secs) | Out-Null } else { & $global:NightSkyExe activity end $id --failed --detail ('Failed after {0:n0}s' -f $secs) | Out-Null }",
    '    }',
    '  }',
    '  $global:LASTEXITCODE = $code',
    "  if (-not $ok) { Write-Error '' -ErrorAction Ignore }",
    '  & $global:NightSkyPrompt',
    '}',
  ].join('\n')
}
const Copies = (props: { text: () => Promise<string>; done: string }) => <button class="btn" onClick={() => props.text().then((t) => copy(t, props.done)).catch(fail)}>Copy it</button>
export const CodingHook = () => <Copies text={codingHook} done="Copied: paste it into that file" />
export const PowerShellHook = () => <Copies text={powerShellHook} done="Copied: paste it into your PowerShell profile" />

export const Extensions = () => {
  const names = () => (status()?.clients ?? []).map((c) => ({ vscode: 'VS Code', browser: 'Browser' })[c as 'vscode']).filter(Boolean)
  return <span class="quiet-word">{names().length ? `Connected: ${names().join(', ')}` : 'Not connected'}</span>
}

// ---- Project Night Sky itself

export const Autostart = () => (
  <Show when={status()} fallback={<span class="quiet-word">Project Night Sky isn't running</span>}>
    <Toggle on={status()!.autostart} onChange={async (on) => { await tell({ op: 'autostart', on }, `Start with Windows: ${on ? 'on' : 'off'}`); setTimeout(refreshStatus, 300) }} />
  </Show>
)
export const Pause = () => (
  <button class="btn" disabled={!status()} onClick={async () => { await tell({ op: status()?.paused ? 'resume' : 'pause' }, status()?.paused ? 'Resumed' : 'Paused'); setTimeout(refreshStatus, 300) }}>{status()?.paused ? 'Resume' : 'Pause'}</button>
)

/** Everything closes and Windows' own desktop is back; the same button starts it again. */
export function Close() {
  const [busy, setBusy] = createSignal(false)
  const close = async () => {
    const lock = get('lock.on') ? ' Its lock screen stays: that has a switch of its own.' : ''
    if (!(await ask({ title: 'Close Project Night Sky?', body: `Windows' own taskbar, Start, Alt+Tab and right-click menu come back now. Your settings stay as they are.${status()?.autostart ? ' It starts again when you next sign in, unless you turn off Start with Windows.' : ''}${lock}`, yes: 'Close it', no: 'Keep it on' }))) return
    setBusy(true)
    try {
      await api.closeDaemon()
      say("Closed. Windows' own desktop is back")
    } catch (e) {
      say(String(e), true)
    }
    await refreshStatus()
    setBusy(false)
  }
  return (
    <Show when={status()} fallback={<button class="btn" onClick={() => void startNightSky()}>Start it</button>}>
      <button class="btn" disabled={busy()} onClick={() => void close()}>{busy() ? 'Closing…' : 'Close it'}</button>
    </Show>
  )
}

export const Remove = () => <button class="btn quiet" onClick={() => void api.open('ms-settings:appsfeatures')}>Windows' list of apps</button>

export function Version() {
  const check = async () => {
    let version: string | null
    try {
      version = await api.updateCheck()
    } catch {
      return say("The update server can't be reached. Nothing changed.", true)
    }
    if (!version) return say('Project Night Sky is up to date')
    try {
      if (await ask({ title: `Version ${version} is ready`, body: 'Project Night Sky stops, updates and starts again.', yes: 'Install it', no: 'Not now' })) await api.updateInstall()
    } catch {
      say(`Version ${version} couldn't be installed. The one you have still works.`, true)
    }
  }
  return (
    <>
      <span class="quiet-word">{status() ? `${status()!.version ?? ''}${status()!.memory_kb ? `, using ${Math.round(status()!.memory_kb! / 1024)} MB` : ''}` : ''}</span>
      <button class="btn" onClick={check}>Look for an update</button>
    </>
  )
}

export const SettingsFile = () => (
  <>
    <button class="btn" title={model().path} onClick={() => api.open('settings')}>Open it</button>
    <button class="btn quiet" onClick={() => api.open('scripts')}>Scripts folder</button>
  </>
)

/** What the installer puts beside Project Night Sky: the notices and the fonts' licences. */
export const Licences = () => <button class="btn" onClick={() => api.open('licences')}>Open them</button>

// ---- changes and backup

/** The last changes, each with a way back, and everything that isn't as it came. */
export function Changes() {
  const [all, setAll] = createSignal(false)
  const [open, setOpen] = createSignal<string | null>(null)
  const list = () => (all() ? changes() : changes().slice(0, 8))
  const by = () => PAGES.filter((p) => hasDial() || !p.dial).map((p) => ({ page: p, list: settingsOn(p.id).filter(isChanged) })).filter((g) => g.list.length)
  return (
    <>
      <div class="lines">
        <For each={list()} fallback={<p class="empty-line">Nothing yet. What you change shows here, with a way back.</p>}>
          {(c) => {
            const w = changeWords(c, usual)
            return (
              <div class="line">
                <div class="says"><div class="name">{w.title}{w.to ? `: ${w.to}` : ''}</div><div class="help">{[pageName(w.page), whenWords(c.at)].filter(Boolean).join(', ')}</div></div>
                <Show when={c.undo !== false} fallback={<span class="quiet-word">Can't be undone</span>}><button class="btn small" aria-label={`Undo ${w.title}`} onClick={() => undoNamed(c.id, w.title)}>Undo</button></Show>
              </div>
            )
          }}
        </For>
        <Show when={!all() && changes().length > 8}><div class="bar after"><button class="btn quiet" onClick={() => setAll(true)}>Show all {changes().length}</button></div></Show>
      </div>
      <h3>Not as it came</h3>
      <div class="lines">
        <For each={by()} fallback={<p class="empty-line">Everything is as it came.</p>}>
          {({ page, list }) => (
            <>
              <button class="sub-link" aria-expanded={open() === page.id} onClick={() => setOpen(open() === page.id ? null : page.id)}>
                <span class="name">{pageName(page.id)}</span>
                <span class="state">{list.length} changed</span>
                <Mark name="go" size={16} class={open() === page.id ? 'turned' : ''} />
              </button>
              <Show when={open() === page.id}>
                <div class="folded">
                  <For each={list}>
                    {(s) => (
                      <div class="line">
                        <button class="says link-row" onClick={() => go({ page: s.page, id: s.id })}><span class="name">{s.title}</span> <span class="help">{keysOf(s).map((k) => valueWords(s, get(k))).join(', ')}, usually {keysOf(s).map((k) => valueWords(s, usual(k))).join(', ')}</span></button>
                        <button class="btn small" aria-label={`Put ${nameOf(s)} back`} onClick={() => void putBack(s)}>Put it back</button>
                      </div>
                    )}
                  </For>
                  <Show when={goingBack(list).back.length > 1}><div class="bar after"><Show when={goingBack(list).stays}><span class="quiet-word">{goingBack(list).stays}</span></Show><button class="btn quiet" onClick={() => void putAllBack(list, pageName(page.id))}>Put {goingBack(list).stays ? `the other ${goingBack(list).back.length}` : `all ${list.length}`} back</button></div></Show>
                </div>
              </Show>
            </>
          )}
        </For>
      </div>
    </>
  )
}

export function Backup() {
  const bring = async (file: File) => {
    try {
      const text = await file.text()
      const runs = (await api.importPreview(text)) ?? []
      if (runs.length && !(await ask({ title: 'This file would run these on your PC', body: 'Only bring it in if you trust where it came from.', lines: runs, yes: 'Bring it in', no: 'Keep what I have' }))) return
      takeModel(await api.importSettings(text))
      // Project Night Sky reads the dock and typing only when it starts, and would write over them.
      api.ipc({ op: 'reload_data' }).catch(() => {})
      say('It’s in. A copy of what you had is kept in backups')
    } catch (e) {
      fail(e)
    }
  }
  const out = async () => {
    try {
      const where = await api.exportSettings()
      if (where) sayPath(`Saved to ${where}`, where)
    } catch (e) {
      fail(e)
    }
  }
  return <><button class="btn" onClick={out}>Save a file</button><FileButton accept=".nightsky-backup,.toml" class="btn quiet" onFile={bring}>Bring one in</FileButton></>
}

export function StartOver() {
  const go = async () => {
    if (!(await ask({ title: 'Put everything back to how it came?', body: 'Every setting, key and wheel. A copy of your file goes in backups.', yes: 'Start over', no: 'Keep my settings' }))) return
    try {
      takeModel(await api.resetAll())
      undoable('Everything: as it came', async () => takeModel(await api.restoreSettings()))
    } catch (e) {
      fail(e)
    }
  }
  return <button class="btn" onClick={go}>Start over</button>
}

/** Settings in your file that no row shows. */
export function OnlyInFile() {
  const ELSEWHERE = /^(controls|contexts|wheels|app|apps|mods|wallpaper_sets|launch|config_version|version)(\.|$)/
  const extra = () => (model().mine ?? []).filter((k) => !ELSEWHERE.test(k) && !setting(k) && !setting(k.slice(0, k.lastIndexOf('.'))))
  return (
    <>
      <span class="quiet-word" title={extra().join('\n')}>{extra().length ? `${extra().slice(0, 3).join(', ')}${extra().length > 3 ? ` and ${extra().length - 3} more` : ''}` : 'Nothing of yours is only there'}</span>
      <button class="btn" onClick={() => api.open('settings')}>Open the file</button>
    </>
  )
}

// ---- help

/** One thing that isn't working, why, and what puts it right. */
export function HelpList() {
  whileInFront(lookForProblems)
  return (
    <div class="lines">
      <For each={problems()} fallback={<p class="empty-line all-well"><Mark name="tick" size={16} weight={2.2} /> Nothing is wrong that Project Night Sky can see.</p>}>
        {(p) => (
          <div class="line">
            <div class="says"><div class="name">{p.title}</div><div class="help">{p.why}</div></div>
            <Show when={p.at}><button class="btn small quiet" onClick={() => go(p.at!)}>Show me</button></Show>
            <Show when={p.fix}><button class="btn small" onClick={() => void p.fix!.run()}>{p.fix!.label}</button></Show>
          </div>
        )}
      </For>
    </div>
  )
}
export const Report = () => <button class="btn" onClick={() => api.diagnostics().then((t) => copy(t, 'Copied')).catch(fail)}>Copy it</button>
export const Log = () => <button class="btn" onClick={() => api.open('log')}>Open it</button>
export const WelcomeAgain = () => <button class="btn" onClick={() => setWelcoming(true)}>Show it</button>
