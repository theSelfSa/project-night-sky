// The window in the theme you have: the same tokens the wheel and island draw from.

/** A colour's lightness as the eye has it, 0 to 1; nothing for one that isn't plain hex. */
export function lightness(colour: string | undefined): number | null {
  const hex = /^#([0-9a-f]{6})/i.exec(colour ?? '')?.[1]
  if (!hex) return null
  const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255).map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)

/** Which of the two reads best on a colour. */
export function readable(on: string | undefined, choices: (string | undefined)[]): string {
  const back = lightness(on)
  const best = choices.filter((c): c is string => lightness(c) !== null).sort((a, b) => contrast(lightness(b)!, back ?? 0) - contrast(lightness(a)!, back ?? 0))[0]
  return back === null ? best ?? '#ffffff' : contrast(lightness(best) ?? 0, back) >= 4 ? best : lightness('#ffffff') !== null && contrast(1, back) > contrast(0, back) ? '#ffffff' : '#000000'
}

const TOKENS: Record<string, string> = { '--void': 'panel', '--t-raise': 'raise', '--t-line': 'line', '--line-3': 'line-strong', '--ink': 'ink', '--soft': 'soft', '--t-dim': 'dim', '--signal': 'signal', '--warm': 'accent', '--nominal': 'good' }
/** The lettering every theme has unless it brings its own: too heavy for a page of settings. */
const PLAIN = 'Shippori Mincho B1'

const lettering = (v: Record<string, string>) => `${v['font-ui'] ? `'${v['font-ui']}', ` : ''}'Chakra Petch', 'Segoe UI Variable Text', sans-serif`

/** How solid the small drawings are, for how much shows through the real thing. */
export const solidity = (v: Record<string, string>) => `${100 - Math.round(70 * (Number(v['see-through']) || 0))}%`

/** A look's colours and font, for one drawing of something that has its own. */
export const tokensOf = (v: Record<string, string>): Record<string, string> => ({
  ...Object.fromEntries(Object.entries(TOKENS).filter(([, token]) => v[token]).map(([css, token]) => [css, v[token]])),
  '--on-signal': readable(v.signal, [v.panel, v.ink]),
  '--solid': solidity(v),
  'font-family': lettering(v),
})

export function applyTheme(v: Record<string, string>) {
  const root = document.documentElement
  // Scrollbars, menus, the scrim and shadows follow whether the theme is light.
  root.dataset.scheme = (lightness(v.panel) ?? 0) > 0.3 ? 'light' : 'dark'
  for (const [css, token] of Object.entries(TOKENS)) if (v[token]) root.style.setProperty(css, v[token])
  root.style.setProperty('--on-signal', readable(v.signal, [v.panel, v.ink]))
  root.style.setProperty('--solid', solidity(v))
  root.style.setProperty('--body', lettering(v))
  root.style.setProperty('--display', v['font-display'] && v['font-display'] !== PLAIN ? `'${v['font-display']}', 'Chakra Petch', sans-serif` : 'var(--body)')
  if (v['font-mono']) root.style.setProperty('--mono', `'${v['font-mono']}', 'Cascadia Mono', monospace`)
  // How round the theme is, from the corners of its widgets.
  const round = Number(v['widget-radius'])
  root.style.setProperty('--round', String(Number.isFinite(round) && v['widget-radius'] ? Math.min(1.25, Math.max(0.15, round / 14)) : 1))
}
