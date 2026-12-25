// What a theme's small desktop is drawn with, from the theme's own values.
import { lightness, readable } from './theme.ts'

export type Form = 'clamp' | 'shutter' | 'elbow' | 'vee'
const form = (v: string | undefined): Form => (v === 'shutter' || v === 'elbow' || v === 'vee' ? v : 'clamp')
const face = (name: string | undefined) => `${name ? `'${name}', ` : ''}'Chakra Petch', sans-serif`

export function deskOf(v: Record<string, string>) {
  const light = (lightness(v.panel) ?? 0) > 0.3
  return {
    light,
    body: v.panel, ink: v.ink, soft: v.soft, dim: v.dim, line: v['line-strong'] ?? v.line, signal: v.signal, accent: v.accent,
    onSignal: readable(v.signal, [v.panel, v.ink]),
    /** Words on the wallpaper. */
    onWall: light ? v['widget-ink-dark'] ?? v.ink : v['widget-ink'] ?? v.ink,
    island: form(v['island-form']), dock: form(v['dock-form']),
    islandBody: v['island-solid'] ?? v.panel, dockBody: v['dock-solid'] ?? v.panel, dockBorder: v['line-strong'] ?? v.line, open: v['dock-indicator'] ?? v.signal,
    /** A theme that draws thick lines shows it here too. */
    outline: Number(v['outline-width']) > 2 ? 2 : 0.8,
    ui: face(v['font-ui']), display: face(v['font-display']), clock: face(v['clock-font'] || v['font-display']),
  }
}

/** The outline of the island's body, w by h, as Project Night Sky cuts it (island/form.rs):
 * the dock's is the same upside down. */
export function bodyOf(f: Form, w: number, h: number): string {
  const c = Math.min(7, h * 0.32)
  if (f === 'elbow') return `M${h / 2} 0H${w - 1.5}q1.5 0 1.5 1.5V${h - 1.5}q0 1.5-1.5 1.5H${h / 2}A${h / 2} ${h / 2} 0 0 1 ${h / 2} 0z`
  if (f === 'shutter') return `M${c} 0H${w}V${h - c}L${w - c} ${h}H0V${c}z`
  if (f === 'clamp') return `M0 0H${w}V${h - c}L${w - c} ${h}H${c}L0 ${h - c}z`
  const [side, half] = [h - 2.5, w * 0.17]
  return `M0 0H${w}V${side - c}L${w - c} ${side}H${w / 2 + half + 2.5}L${w / 2 + half} ${h}H${w / 2 - half}L${w / 2 - half - 2.5} ${side}H${c}L0 ${side - c}z`
}
