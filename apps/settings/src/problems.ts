// What isn't working and why, in one place, each with what puts it right.
// Home shows the first; Help shows them all.
import { createMemo, createSignal } from 'solid-js'
import { api } from './api'
import { say } from './components/ui'
import type { Place } from './list'
import { standing } from './lock'
import { triggerCaps } from './model'
import { askLock, lockState, model, offline, lastStatus, setLockState, refreshStatus, status, takeModel, tell } from './store'

export type Problem = { id: string; title: string; why: string; fix?: { label: string; run: () => unknown }; at?: Place }

// These take a question of their own, asked when Home or Help is looked at.
const [keys, setKeys] = createSignal('off')
const [stopped, setStopped] = createSignal<{ id: string; error: string | null }[]>([])
export const lookForProblems = () =>
  Promise.allSettled([
    askLock(),
    api.keysState().then((s) => setKeys(s ?? 'off')),
    api.ipc({ op: 'mods_status' }).then((r: any) => setStopped((r?.mods ?? []).filter((m: any) => m.state === 'stopped'))),
  ])

export async function startNightSky() {
  try {
    await api.startDaemon()
    say('Starting Project Night Sky…')
    for (const ms of [600, 1200, 2400]) {
      await new Promise((r) => setTimeout(r, ms))
      await refreshStatus()
      if (!offline()) return
    }
    say("Project Night Sky didn't start. Its log, in Help, says why", true)
  } catch (e) {
    say(String(e), true)
  }
}

const PIECES: Record<string, [string, string]> = { dock: ['The dock', 'dock'], island: ['The island', 'island'], switcher: ['Alt+Tab', 'windows/alt-tab'], glass: ['Glass', 'windows/glass'], effects: ['Window effects', 'windows/effects'], snapping: ['Snapping', 'windows/snapping'], start: ['Start', 'start'], panels: ['The panels', 'dock/panels'] }
const both = (list: string[]) => (list.length < 2 ? list[0] ?? '' : `${list.slice(0, -1).join(', ')} and ${list[list.length - 1]}`)

async function lockAgain() {
  say('Windows will ask for permission')
  try {
    const r = await api.lockSet(true)
    takeModel(r.model)
    setLockState(r.state)
    say('The lock screen is set up again')
  } catch (e) {
    say(String(e), true)
  }
}
async function keysAgain() {
  say('Windows will ask for permission')
  try {
    setKeys(await api.keysSet(true))
    say('It works again')
  } catch (e) {
    say(String(e), true)
  }
}

export const problems = createMemo((): Problem[] => {
  const m = model()
  if (!m) return []
  const out: Problem[] = []
  if (offline()) out.push({ id: 'off', title: "Project Night Sky isn't running", why: 'You can change settings, but nothing on your desktop follows until it runs.', fix: { label: 'Start it', run: startNightSky } })
  const s = status()
  if (s?.paused) out.push({ id: 'paused', title: 'Project Night Sky is paused', why: 'Your keys and buttons do what they always did.', fix: { label: 'Resume', run: async () => { await tell({ op: 'resume' }); setTimeout(refreshStatus, 300) } } })
  if (m.ignored?.length) out.push({ id: 'ignored', title: m.ignored.length === 1 ? 'A line in your settings file does nothing' : `${m.ignored.length} lines in your settings file do nothing`, why: both(m.ignored.slice(0, 4)), fix: { label: 'Open the file', run: () => api.open('settings') } })
  // What Windhawk's own mods stand in for.
  const held: Record<string, string[]> = { ...(lastStatus()?.windhawk?.held ?? {}) }
  if (lastStatus()?.dock?.windhawk?.length) held.dock ??= lastStatus()!.dock!.windhawk
  if (lastStatus()?.switcher?.held_off) held.switcher ??= ['alt-tab-flip-3d']
  if (lastStatus()?.glass?.held_by?.length) held.glass ??= lastStatus()!.glass!.held_by
  for (const [piece, by] of Object.entries(held)) {
    if (!by?.length || !s) continue
    const [name, page] = PIECES[piece] ?? [piece, 'mods']
    out.push({ id: `held.${piece}`, title: `${name} ${/s$/.test(name) && piece !== 'glass' ? 'wait' : 'waits'} for Windhawk`, why: `Windhawk's ${both(by)} does the same, so Project Night Sky leaves it alone. Turn ${by.length > 1 ? 'those mods' : 'that mod'} off in Windhawk to have Project Night Sky's. Mods can bring ${by.length > 1 ? 'their' : 'its'} settings over.`, at: { page } })
  }
  if (s?.win_key?.screen_reader && (m.start?.win_key || m.start?.win_a)) out.push({ id: 'reader', title: "The Windows key opens Windows' own Start", why: "A screen reader is on, and it can't read Project Night Sky's Start. Win+A is Windows' too. Both come back when the screen reader closes.", at: { page: 'keys/windows', id: 'start.win_key' } })
  if (s?.shortcuts_taken?.length) out.push({ id: 'taken', title: `Another app has ${both(s.shortcuts_taken.map((k) => triggerCaps(k).join('+')))}`, why: `${s.shortcuts_taken.length === 1 ? "That shortcut doesn't" : "Those shortcuts don't"} reach Project Night Sky. Pick ${s.shortcuts_taken.length === 1 ? 'a different one' : 'different ones'}, or change it in the other app.`, fix: { label: 'Change it', run: () => import('./go').then((g) => g.go({ page: 'keys', id: 'controls.map' })) } })
  if (m.lock?.on && lockState() && lockState() !== 'on') out.push({ id: 'lock', title: "The lock screen isn't Project Night Sky's now", why: `${standing(true, lockState())}.`, fix: { label: lockState() === 'update' ? 'Update it' : 'Set it up again', run: lockAgain } })
  if (keys() === 'update' || keys() === 'stopped') out.push({ id: 'keys', title: keys() === 'update' ? 'The helper for admin windows needs an update' : 'The helper for admin windows stopped', why: "Shortcuts don't reach Project Night Sky while an app running as administrator is in front.", fix: { label: keys() === 'update' ? 'Update it' : 'Start it', run: keysAgain } })
  for (const mod of stopped()) out.push({ id: `mod.${mod.id}`, title: `The mod ${mod.id} stopped`, why: mod.error ?? 'It had too many errors.', fix: { label: 'Start it again', run: async () => { await tell({ op: 'mod_restart', id: mod.id }, 'Starting it again'); setTimeout(lookForProblems, 800) } }, at: { page: 'mods', which: mod.id } })
  for (const [app, how] of Object.entries(s?.look?.exports ?? {})) if (how && how !== 'on') out.push({ id: `export.${app}`, title: `${{ terminal: 'Windows Terminal', vscode: 'VS Code', windows_theme: 'The Windows theme' }[app] ?? app} didn't take the colours`, why: how, at: { page: 'themes/other-apps', id: `exports.${app}` } })
  for (const e of s?.glass?.errors ?? []) out.push({ id: `glass.${e}`, title: "Glass couldn't change a window", why: e, at: { page: 'windows/glass' } })
  if (s?.glass?.inside?.dll?.error) out.push({ id: 'glass.inside', title: "Glass can't go inside apps", why: s.glass.inside.dll.error, at: { page: 'windows/glass' } })
  return out
})
