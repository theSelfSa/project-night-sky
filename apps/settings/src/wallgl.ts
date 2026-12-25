// The wallpaper transitions in Settings: the very shaders Project Night Sky draws with
// (wall-shaders.json, written from the daemon's build), played in WebGL2 on
// two pictures. Where WebGL2 can't start, it plays a plain cross-fade.

/** The uniform block, as `prelude.wgsl` lays it out: 15 vec4s, std140. */
export const UNIFORM_FLOATS = 15 * 4

/** Cubic in and out, as the daemon eases a Glide: 0 stays 0 and 1 stays 1. */
export function ease(t: number): number {
  const x = Math.min(1, Math.max(0, t))
  if (x >= 1) return 1
  return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2
}

/** Where a transition starts, as `[wallpaper] origin` says, in canvas fractions. */
export function originOf(origin: string, pointer: [number, number] | null): [number, number] {
  switch (origin) {
    case 'pointer': return pointer ?? [0.5, 0.5]
    case 'dock': return [0.5, 1]
    case 'dial': return [0.5, 0.72]
    default: return [0.5, 0.5]
  }
}

/** Where a picture's subject is: its centre (fractions of the picture) and spread (fractions of its height). */
export type Subject = [number, number, number]

/** The uniforms for one frame, both pictures filling a `w`×`h` screen: as the daemon's `Uniforms::whole`,
 * with whether each picture has a subject mask and where the new one's subject is (as `gpu::with_masks`). */
export function uniforms(progress: number, w: number, h: number, seed: number, seconds: number, origin: [number, number], masks: [boolean, boolean] = [false, false], subject: Subject | null = null): Float32Array {
  const u = new Float32Array(UNIFORM_FLOATS)
  const put = (i: number, v: number[]) => u.set(v, i * 4)
  put(0, [progress, w / Math.max(h, 1), seed, seconds])
  put(1, [0, 0, 1, 1])
  put(2, [0, 0, 1, 1])
  put(3, [0, 0, 0, 1])
  put(4, [0, 0, 0, 1])
  put(5, [0, 0, 1, 1])
  put(6, [w, h, 0, 0])
  put(7, [origin[0], origin[1], 1, 0])
  put(8, [1, 0.7, 0.3, 1])
  put(9, [1, 1, 1, 1])
  put(10, [1, 1, 1, 1])
  put(11, [1, 1, 1, 0])
  put(12, [0, 0, 1.4, 0])
  put(13, [masks[0] ? 1 : 0, masks[1] ? 1 : 0, 0, 0])
  put(14, masks[1] && subject ? [subject[0], subject[1], subject[2], 1] : [0, 0, 0, 0])
  return u
}

/** Names that aren't simply the id in words. */
const NAMES: Record<string, string> = { 'speed-lines': 'Anime speed-lines' }

/** A transition's name as people read it: "soft-wipe" is "Soft wipe". */
export const transitionName = (id: string) => NAMES[id] ?? (id ? id[0].toUpperCase() + id.slice(1).replace(/-/g, ' ') : id)

export type Shaders = Record<string, string>

/** The built transitions, from the shaders' copy (the vertex shader is under ""). */
export const builtOf = (shaders: Shaders) => Object.keys(shaders).filter((k) => k !== '')

/** The stand-in pictures' subjects: the evening's sun and the morning's tree. */
export const SUBJECTS: [Subject, Subject] = [[0.68, 0.62, 0.12 / Math.SQRT2], [0.3, 0.5, 0.17 / Math.SQRT2]]

/** Two stand-in pictures: an evening and a morning; with `masks`, only their subjects, white on black. */
export function pictures(w: number, h: number, masks = false): [HTMLCanvasElement, HTMLCanvasElement] {
  const make = (paint: (g: CanvasRenderingContext2D) => void) => {
    const c = document.createElement('canvas')
    c.width = w
    c.height = h
    paint(c.getContext('2d')!)
    return c
  }
  if (masks) {
    const disc = (s: Subject, r: number) => make((g) => {
      g.fillStyle = '#000'
      g.fillRect(0, 0, w, h)
      g.fillStyle = '#fff'
      g.beginPath()
      g.arc(w * s[0], h * s[1], h * r, 0, Math.PI * 2)
      g.fill()
    })
    return [disc(SUBJECTS[0], 0.12), disc(SUBJECTS[1], 0.17)]
  }
  const evening = make((g) => {
    const sky = g.createLinearGradient(0, 0, 0, h)
    sky.addColorStop(0, '#1b1440')
    sky.addColorStop(0.55, '#c2456b')
    sky.addColorStop(1, '#f3a35a')
    g.fillStyle = sky
    g.fillRect(0, 0, w, h)
    g.fillStyle = '#ffd98a'
    g.beginPath()
    g.arc(w * 0.68, h * 0.62, h * 0.12, 0, Math.PI * 2)
    g.fill()
    g.fillStyle = '#2a1430'
    g.beginPath()
    g.moveTo(0, h)
    for (let x = 0; x <= w; x += w / 8) g.lineTo(x, h * (0.72 + 0.08 * Math.sin(x / w * 7)))
    g.lineTo(w, h)
    g.fill()
  })
  const morning = make((g) => {
    const sky = g.createLinearGradient(0, 0, 0, h)
    sky.addColorStop(0, '#7fd3e8')
    sky.addColorStop(1, '#e8f4d8')
    g.fillStyle = sky
    g.fillRect(0, 0, w, h)
    g.fillStyle = '#3f8f5a'
    g.beginPath()
    g.moveTo(0, h)
    for (let x = 0; x <= w; x += w / 10) g.lineTo(x, h * (0.6 + 0.1 * Math.cos(x / w * 5)))
    g.lineTo(w, h)
    g.fill()
    g.fillStyle = '#25603a'
    g.fillRect(0, h * 0.84, w, h * 0.16)
    // A round tree: the morning's subject.
    g.fillStyle = '#5a3b22'
    g.fillRect(w * 0.3 - h * 0.02, h * 0.5, h * 0.04, h * 0.3)
    g.fillStyle = '#2f7a3c'
    g.beginPath()
    g.arc(w * 0.3, h * 0.5, h * 0.17, 0, Math.PI * 2)
    g.fill()
  })
  return [evening, morning]
}

export type Player = {
  /** Plays `id` once over `ms`, from one picture to the other; the next play goes back. */
  play: (id: string, ms: number, origin: [number, number]) => void
  /** Whether the real shaders run (false: a plain cross-fade stands in). */
  real: boolean
  stop: () => void
  /** Draws `id` at `progress`, still; false when its shader won't run here. */
  at: (id: string, progress: number) => boolean
}

/** A player on `canvas`. */
export function player(canvas: HTMLCanvasElement, shaders: Shaders): Player {
  const [a, b] = pictures(canvas.width, canvas.height)
  const gl = canvas.getContext('webgl2', { premultipliedAlpha: true, antialias: false })
  let frame = 0
  let flip = false
  const stop = () => cancelAnimationFrame(frame)
  const run = (ms: number, draw: (p: number, seconds: number) => void) => {
    stop()
    const start = performance.now()
    const step = (now: number) => {
      const t = (now - start) / ms
      draw(ease(t), (now - start) / 1000)
      if (t < 1) frame = requestAnimationFrame(step)
    }
    frame = requestAnimationFrame(step)
  }
  if (!gl) {
    const g = canvas.getContext('2d')!
    g.drawImage(a, 0, 0)
    return {
      real: false,
      stop,
      at: () => false,
      play: (_id, ms) => {
        const [from, to] = flip ? [b, a] : [a, b]
        flip = !flip
        run(ms, (p) => {
          g.globalAlpha = 1
          g.drawImage(from, 0, 0)
          g.globalAlpha = p
          g.drawImage(to, 0, 0)
          g.globalAlpha = 1
        })
      },
    }
  }
  const texture = (pic: HTMLCanvasElement) => {
    const t = gl.createTexture()
    gl.bindTexture(gl.TEXTURE_2D, t)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, pic)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
    return t
  }
  const textures = [texture(a), texture(b)]
  const [ma, mb] = pictures(canvas.width, canvas.height, true)
  const maskOf = (pic: HTMLCanvasElement) => {
    const t = gl.createTexture()
    gl.bindTexture(gl.TEXTURE_2D, t)
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, gl.RED, gl.UNSIGNED_BYTE, pic)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
    return t
  }
  const masks = [maskOf(ma), maskOf(mb)]
  const compile = (type: number, src: string) => {
    const s = gl.createShader(type)!
    gl.shaderSource(s, src)
    gl.compileShader(s)
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? 'shader')
    return s
  }
  const vs = compile(gl.VERTEX_SHADER, shaders[''])
  const programs = new Map<string, WebGLProgram | null>()
  const programOf = (id: string) => {
    if (programs.has(id)) return programs.get(id)!
    let p: WebGLProgram | null = null
    try {
      const fs = compile(gl.FRAGMENT_SHADER, shaders[id] ?? shaders.fade)
      p = gl.createProgram()!
      gl.attachShader(p, vs)
      gl.attachShader(p, fs)
      gl.linkProgram(p)
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) ?? 'link')
      const block = gl.getUniformBlockIndex(p, 'Uniforms_block_0Fragment')
      if (block !== gl.INVALID_INDEX) gl.uniformBlockBinding(p, block, 0)
    } catch (e) {
      console.warn(`wallpaper preview: ${id}: ${e}`)
      p = null
    }
    programs.set(id, p)
    return p
  }
  const buffer = gl.createBuffer()
  gl.bindBuffer(gl.UNIFORM_BUFFER, buffer)
  gl.bufferData(gl.UNIFORM_BUFFER, UNIFORM_FLOATS * 4, gl.DYNAMIC_DRAW)
  gl.bindBufferBase(gl.UNIFORM_BUFFER, 0, buffer)
  gl.bindVertexArray(gl.createVertexArray())
  const draw = (p: WebGLProgram, progress: number, seconds: number, origin: [number, number], seed: number, from: number) => {
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.useProgram(p)
    gl.bindBuffer(gl.UNIFORM_BUFFER, buffer)
    // The preview's pictures have known subjects, so Ink bleed and Dust show theirs.
    const s = SUBJECTS[1 - from]
    const subject: Subject = [s[0], s[1], s[2]]
    gl.bufferSubData(gl.UNIFORM_BUFFER, 0, uniforms(progress, canvas.width, canvas.height, seed, seconds, origin, [true, true], subject))
    const units = [[0, '_group_0_binding_2_fs', textures[from]], [1, '_group_0_binding_3_fs', textures[1 - from]], [2, '_group_0_binding_4_fs', masks[from]], [3, '_group_0_binding_5_fs', masks[1 - from]]] as const
    for (const [unit, name, tex] of units) {
      gl.activeTexture(gl.TEXTURE0 + unit)
      gl.bindTexture(gl.TEXTURE_2D, tex)
      gl.uniform1i(gl.getUniformLocation(p, name), unit)
    }
    gl.drawArrays(gl.TRIANGLES, 0, 3)
  }
  const still = programOf('fade')
  if (still) draw(still, 0, 0, [0.5, 0.5], 0.37, 0)
  return {
    real: true,
    stop,
    at: (id, progress) => {
      const p = programOf(id)
      if (!p) return false
      stop()
      draw(p, progress, 0, [0.5, 0.5], 0.37, 0)
      return gl.getError() === gl.NO_ERROR
    },
    play: (id, ms, origin) => {
      const p = programOf(id) ?? programOf('fade')
      if (!p) return
      const from = flip ? 1 : 0
      flip = !flip
      const seed = Math.random()
      run(ms, (progress, seconds) => draw(p, progress, seconds, origin, seed, from))
    },
  }
}
