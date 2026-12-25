import { render } from 'solid-js/web'
import { getCurrentWindow } from '@tauri-apps/api/window'
import './styles.css'

async function start() {
  if (import.meta.env.DEV && !('__TAURI_INTERNALS__' in window)) await (await import('./preview')).install()
  // The widget editor's side panel is a window of its own, with nothing of the other's.
  const { default: Shown } = getCurrentWindow().label === 'widgets' ? await import('./widgets/Panel') : await import('./App')
  render(() => <Shown />, document.getElementById('root')!)
}
void start()
