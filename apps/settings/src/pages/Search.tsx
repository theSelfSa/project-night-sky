// What a search found: the settings themselves, ready to change, by the page
// they're on, then pages, themes, apps and the rest.
import { For, Show, createMemo, createResource } from 'solid-js'
import { api } from '../api'
import { Mark } from '../components/Mark'
import { SettingRow } from '../components/SettingRow'
import { find, type Extra } from '../find'
import { go, query } from '../go'
import { placeOf, setting } from '../list'
import { CHOICES } from '../model'
import { hasDial, model } from '../store'

// Themes and mods are asked for once, with the first search.
const [themes] = createResource(() => query().trim() || null, () => api.themeList().then((l) => l?.themes ?? []).catch(() => []))
const [mods] = createResource(() => query().trim() || null, () => api.modsList().then((l) => l ?? []).catch(() => []))

export default function Search() {
  const extras = createMemo((): Extra[] => [
    ...(themes() ?? []).filter((t) => !t.broken).map((t): Extra => ({ title: t.name, note: 'Theme', words: 'theme', place: { page: 'themes' } })),
    ...[['system', model().wheels.system?.title ?? 'System'], ['power', model().wheels.power?.title ?? 'Power'], ...model().contexts.map((c) => [c.key, c.name])].map(([which, title]): Extra => ({ title: `${title} wheel`, note: 'Wheel', place: { page: 'wheels', which } })),
    ...model().apps.map((a): Extra => ({ title: a.name, note: 'App', words: 'app', place: { page: 'apps', which: a.name } })),
    ...(mods() ?? []).filter((m) => m.manifest).map((m): Extra => ({ title: m.manifest!.name, note: 'Mod', words: `mod ${m.manifest!.settings.map((f) => f.label ?? '').join(' ')}`, place: { page: 'mods', which: m.id } })),
    ...CHOICES.map((c): Extra => ({ title: c.label, note: 'A key can do this', words: c.group, place: { page: 'keys', id: 'controls.map' } })),
  ])
  const found = createMemo(() => find(query(), extras(), hasDial()))
  return (
    <main class="page" data-page="search">
      <header class="head"><div class="titles"><h1 role="status">{found().count === 0 ? 'No settings' : found().count === 1 ? '1 setting' : `${found().count} settings`} for “{query().trim()}”</h1></div></header>
      <For each={found().settings.map((g) => g.page)}>
        {(page) => (
          <section>
            <h2><button class="link-row" onClick={() => go({ page })}>{placeOf(page)}</button></h2>
            <div class="box"><For each={(found().settings.find((g) => g.page === page)?.items ?? []).map((s) => s.id)}>
              {(id) => <Show when={setting(id)!.big || !setting(id)} fallback={<SettingRow s={setting(id)!} alone />}><button class="sub-link" onClick={() => go({ page, id })}><span class="name">{setting(id)!.title}</span><span class="state">{setting(id)!.about}</span><Mark name="go" size={16} /></button></Show>}
            </For></div>
          </section>
        )}
      </For>
      <Show when={found().extras.length}>
        <section>
          <h2>Also</h2>
          <div class="box"><For each={found().extras}>{(e) => <button class="sub-link" onClick={() => go(e.place)}><span class="name">{e.title}</span><span class="state">{e.note}</span><Mark name="go" size={16} /></button>}</For></div>
        </section>
      </Show>
      <p class="foot"><span>Not here? Help says what's switched off or waiting, and why.</span><button class="btn" onClick={() => go({ page: 'nightsky/help' })}>Open Help</button></p>
    </main>
  )
}
