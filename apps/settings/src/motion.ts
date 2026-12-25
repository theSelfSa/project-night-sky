// Whether this window stands still: Project Night Sky's own Motion setting, read the way
// the daemon reads it (`MotionMode::calm` in nightsky-engine's config.rs). And
// what the daemon says holds other apps' window effects off.

/**
 * `mode` is `[motion] mode`, or null before the settings have loaded.
 * Lively always moves and Calm never does. Follow Windows is calm while Windows'
 * animation effects are off: the daemon's reading (`windowsAnimates`) or the
 * window's own (`reducedMotion`, the same switch as WebView2 sees it).
 * Until the settings arrive, the window goes by Windows alone.
 */
export function isCalm(mode: string | null, windowsAnimates: boolean | undefined, reducedMotion: boolean) {
  if (mode === null) return reducedMotion
  if (mode === 'calm') return true
  if (mode === 'windows') return windowsAnimates === false || reducedMotion
  return false
}

/** The pages whose settings calm motion holds, what has to be on for that to matter, and what then doesn't happen. */
const HELD: Record<string, { on: string; so: string }> = {
  'windows/effects': { on: 'builtin.effects', so: 'windows open, close and change size without an effect' },
  'windows/snapping': { on: 'motion.glide', so: "a window you throw doesn't glide" },
}

/** What a page says while calm motion holds its settings off, by the daemon's word (`window_effects.held_by`). */
export function heldByCalm(page: string, heldBy: string[] | undefined, on: (key: string) => boolean): string {
  const held = HELD[page]
  return held && heldBy?.includes('calm motion') && on(held.on) ? held.so : ''
}
