import { Mount } from "@effect/ui"
import { Effect, Queue, Schema, Stream } from "effect"
import { type Spectrum, VoiceClient } from "../voice/VoiceClient.ts"

const State = Schema.Literals(["off", "connecting", "live"])
type State = typeof State.Type

/** The range of pitch shown, from the centre of the display out to its edges. */
const LOW_HZ = 90
const HIGH_HZ = 5000

const clamp = (value: number) => Math.min(1, Math.max(0, value))

/**
 * How loud one slice of pitch is, from 0 to 1. `from` and `to` are positions
 * between the lowest and highest pitch shown, on a scale where each step up is
 * the same musical distance, which is how a voice is heard.
 */
const bandLevel = (bands: Uint8Array | null, binHz: number, from: number, to: number): number => {
  if (bands === null || binHz === 0) return 0
  const hz = (position: number) => LOW_HZ * Math.pow(HIGH_HZ / LOW_HZ, position)
  const low = hz(from)
  const high = hz(to)
  // The display is wide, so at the low end a column is far narrower than one
  // measurement. Reading between measurements keeps neighbours from moving in
  // blocks; a column that spans several takes their average.
  const samples = Math.max(1, Math.ceil((high - low) / binHz))
  let sum = 0
  for (let sample = 0; sample < samples; sample++) {
    const at = Math.min(bands.length - 1, (low + ((sample + 0.5) / samples) * (high - low)) / binHz)
    const below = Math.floor(at)
    const above = Math.min(bands.length - 1, below + 1)
    sum += (bands[below] ?? 0) + ((bands[above] ?? 0) - (bands[below] ?? 0)) * (at - below)
  }
  const average = sum / samples / 255
  // Room noise sits at the bottom of the scale. Above it the curve is steep,
  // so the pitches a voice is actually on stand well clear of the rest.
  return clamp(Math.pow(clamp((average - 0.24) / 0.6), 1.5))
}

const { sin, cos, abs, sqrt, round, max, min, exp } = Math

/** Stable grain, so a change of light doesn't make every pixel flicker. */
const grain = (x: number, y: number) => {
  const hash = Math.imul(x, 374761393) + Math.imul(y, 668265263)
  const value = Math.imul(hash ^ (hash >>> 13), 1274126177)
  return ((value ^ (value >>> 16)) >>> 0) / 4294967296
}

const ramp = (colors: number[][]) => Array.from({ length: 256 }, (_, i) => {
  const index = i / 255 * (colors.length - 1)
  const start = Math.min(colors.length - 2, Math.floor(index))
  const rgb = colors[start]!.map((a, k) => round(a + (colors[start + 1]![k]! - a) * (index - start)))
  return rgb
})

// Keep the shadowed side graphite. Only the ridges of the brighter
// bands catch the blue light, which fades to silver as the user speaks.
const graphite = ramp([
  [9, 9, 10], [23, 23, 25], [41, 42, 45], [66, 69, 75],
  [90, 100, 116], [103, 151, 221], [162, 202, 255], [240, 246, 255]
])
const silver = ramp([
  [12, 12, 13], [50, 50, 53], [102, 105, 110], [181, 185, 193], [250, 251, 253]
])

// Blend between the two palettes as the mic level rises. In particular,
// a little room noise should never flip the entire sphere to white.
const palettes = Array.from({ length: 17 }, (_, step) =>
  graphite.map((rgb, i) => {
    const color = rgb.map((channel, k) => round(channel + (silver[i]![k]! - channel) * step / 16))
    return `rgb(${color.join(",")})`
  })
)

const BANDS = 64

// Use the sphere's smoothed spectrum, so the button beats in time with
// the display without sampling either audio analyser a second time.
const drawMeter = (
  ctx: CanvasRenderingContext2D,
  bands: Float32Array,
  connecting: boolean,
  speaking: boolean,
  time: number
) => {
  ctx.clearRect(0, 0, 27, 27)
  ctx.fillStyle = speaking ? "#d4e5ff" : "#86bdff"
  for (let column = 0; column < 7; column++) {
    const center = 1 - abs(column - 3) / 4
    const level = bands[8 * column + 5]!
    const pulse = (1 + sin(time * (connecting ? 8 : 3.2) - column * 0.96)) / 2
    const height = center * (connecting ? 2.8 * pulse : 0.28 + pulse * 0.86 + 4 * level)
    for (let row = -3; row <= 3; row++) {
      ctx.globalAlpha = clamp(height + 1 - abs(row))
      ctx.fillRect(column * 4, 12 + row * 4, 3, 3)
    }
  }
}

const runMatrix = (
  canvas: HTMLCanvasElement,
  state: () => State,
  read: () => Spectrum,
  reportSpeaking: (active: boolean) => void
) => {
  const ctx = canvas.getContext("2d")
  if (!ctx) return () => undefined

  const still = matchMedia("(prefers-reduced-motion: reduce)")
  let meter: CanvasRenderingContext2D | null = null
  let width = 0
  let height = 0
  let lastFrame = 0
  let lastMode: State | undefined
  let speaking = false
  let lastReply = -Infinity
  let input = 0
  let output = 0
  let connecting = 0
  const bands = new Float32Array(BANDS)
  const resize = () => {
    // All geometry is pixel art. One backing pixel per CSS pixel is enough
    // even on Retina displays, and keeps the full-width canvas inexpensive.
    if (canvas.clientWidth === width && canvas.clientHeight === height) return
    width = canvas.width = canvas.clientWidth
    height = canvas.height = canvas.clientHeight
    // Changing the backing size clears it. Paint before the browser can
    // capture a blank canvas for a panel transition.
    draw(performance.now())
    lastFrame = performance.now()
    lastMode = state()
  }

  const sample = (mode: State, time: number, dt: number) => {
    const spectrum = mode === "live" ? read() : null
    const follow = (level: number, target: number) =>
      target + (level - target) * exp(-dt / (target > level ? 50 : 235))
    let yours = 0
    let reply = 0
    for (let i = 0; i < BANDS; i++) {
      const from = i / BANDS
      const to = (i + 1) / BANDS
      const mic = spectrum ? bandLevel(spectrum.input, spectrum.binHz, from, to) : 0
      const speaker = spectrum ? bandLevel(spectrum.output, spectrum.binHz, from, to) : 0
      bands[i] = follow(bands[i]!, max(mic, speaker))
      yours = max(yours, mic)
      reply = max(reply, speaker)
    }
    input = follow(input, yours)
    output = follow(output, reply)
    // The output meter follows actual playback. Transcript deltas can
    // arrive well before the corresponding audio reaches the speakers.
    if (reply > 0.06) lastReply = time
    if (!spectrum) lastReply = -Infinity
    const active = time - lastReply < 360
    if (active !== speaking) {
      speaking = active
      reportSpeaking(active)
    }
  }

  const draw = (time: number) => {
    if (!width || !height) return
    const dock = height < 100
    const t = still.matches ? 0 : time / 1000
    const energy = max(input, output)
    const micLight = clamp((input - output - 0.04) * 1.65)
    const pulse = sin(t * 1.5)
    const cx = round(width / 2)
    const cy = round(height / 2)
    const baseRadius = dock ? 0 : min(width * 0.23, height * 0.345, 160)
    const radius = baseRadius *
      (1 + (still.matches ? 0 : 0.009 * pulse + energy * 0.042))
    ctx.clearRect(0, 0, width, height)

    if (!dock) {
      // Sparse motes around the silhouette, with a few bright cross-shaped pixels.
      for (let i = 0; i < width * 0.38; i++) {
        const x = round(width * grain(i, 2))
        const y = round(height * grain(i, 3) + sin(i + t * 0.5) * 4)
        const bright = grain(i, 4)
        ctx.globalAlpha = clamp(sin(y / height * Math.PI)) * (0.32 + 0.16 * sin(i + t)) * bright
        ctx.fillStyle = bright > 0.982 ? "#86bafa" : "#bcbcc2"
        if (bright > 0.982) {
          ctx.fillRect(x - 3, y, 7, 1)
          ctx.fillRect(x, y - 3, 1, 7)
        } else {
          const size = bright > 0.7 ? 2 : 1
          ctx.fillRect(x, y, size, size)
        }
      }
    }

    // Project successive rows of a rippling surface. Low frequencies sit
    // closest to the sphere. The front and rear rows travel at different speeds.
    // Both surfaces share a pixel lattice. The first free column is always
    // one pitch past the last solid pixel, even as the sphere breathes.
    const pitch = dock || width >= 1200 ? 4 : 3
    const edge = Math.floor(radius / pitch) * pitch
    const light = palettes[round(micLight * 16)]!
    const amplitude = dock ? height * 0.16 : min(68, height * 0.155)
    const depth = dock ? 6 : 16
    for (let x = cx % pitch; x < width; x += pitch) {
      const dx = x - cx
      if (!dock && abs(dx) <= edge) continue
      // Bring the whole sheet to a single tangent at the equator. Taper
      // the audio displacement too, so loud notes cannot pull it apart.
      const reach = dock ? 1 : clamp((abs(dx) - radius) / (radius * 1.15))
      const spread = reach * reach * (3 - 2 * reach)
      const distance = clamp((abs(dx) - radius) / max(1, cx - radius))
      const index = distance * (BANDS - 1)
      const bin = Math.floor(index)
      const sound = bands[bin]! + (bands[Math.ceil(index)]! - bands[bin]!) * (index - bin)
      const phase = dx / max(48, width * 0.064)
      const sweep = connecting * max(0, 1 - abs(distance - (0.5 - 0.5 * cos(t * 4))) * 5)
      const power = clamp(sound + sweep * 0.7)
      const envelope = 0.25 + 0.75 * sin(distance * Math.PI * 0.84)
      // Draw the two halves from the outside in, leaving the central
      // strand on top where several rows converge on the same pixel.
      for (let row = depth * 2; row >= 0; row--) {
        const z = (row % 2 === 0 ? row : -row - 1) / (2 * depth)
        const wave = 0.63 * sin(phase + t * 0.65 + z * 2.4) +
          0.34 * sin(phase * 1.84 - t * 0.47 - z * 2) + 0.16 * sin(phase * 0.55 + t)
        const offset = wave * envelope + z * (0.68 + (still.matches ? 0 : power * 1.15))
        const y = cy + round(amplitude * spread * offset)
        const focus = 1 - abs(z)
        const brightness = (0.09 + focus ** 3 * 0.48 + power * 0.44) * (1 - 0.66 * distance ** 3)
        const alpha = clamp(brightness * (0.68 + grain(x, row) * 0.32))
        if (row === 0) {
          ctx.globalAlpha = 1 - spread * (1 - alpha)
          ctx.fillStyle = light[round(211 - 23 * spread)]!
          ctx.fillRect(x - 1, y - 1, pitch - 1, pitch - 1)
        } else {
          ctx.globalAlpha = alpha * spread * (dock ? 1 : pitch / 5)
          ctx.fillStyle = z < 0 ? "#828388" : "#a5a6aa"
          ctx.fillRect(x - 1, y - 1, 2, 2)
        }
      }
    }

    if (!dock) {
      ctx.globalAlpha = 1
      const count = Math.ceil(radius * 1.3 / pitch)
      const turn = t * 0.24
      const angleCos = cos(turn)
      const angleSin = sin(turn)
      // Sample the front hemisphere on a square lattice. Warp the latitude
      // with the rotating surface normal to curl the bands around the limb.
      for (let j = -count; j <= count; j++) {
        for (let i = -count; i <= count; i++) {
          const x = i * pitch / radius
          const y = j * pitch / radius
          const r2 = x * x + y * y
          const noise = grain(i, j)
          const px = cx + i * pitch - 1
          const py = cy + j * pitch - 1
          if (r2 > 1) {
            if (abs(y) < 0.1 || noise < 0.68 + (r2 - 1) * 0.65) continue
            ctx.fillStyle = palettes[0]![round(30 + grain(j, i) * 125 * (1.5 - r2))]!
            ctx.fillRect(px, py, pitch - 1, pitch - 1)
            continue
          }
          const z = sqrt(1 - r2)
          const u = x * angleCos + z * angleSin
          const v = z * angleCos - x * angleSin
          const swirl = y + 0.24 * sin(3 * u + 2 * y + turn) +
            0.19 * cos(4 * v - y * 3) + 0.08 * sin(u * 7 - v * 3 + turn * 2)
          const band = sin(swirl * 8 + 1.8 * cos(u * 4 + y * 3) + turn * 3)
          const detail = sin(swirl * 31 + 1.5 * band + turn * 4)
          const sheen = max(0, -0.5 * x - 0.74 * y + 0.45 * z)
          const rim = (1 - z) ** 2
          const scan = connecting * max(0, 1 - 4 * abs(y - sin(t * 4)))
          const value = 0.16 + 0.46 * sheen ** 2 + 0.48 * rim +
            0.16 * band + 0.07 * detail + 0.21 * (noise - 0.45) +
            0.13 * energy + 0.05 * output + 0.14 * scan
          // Carry the strand into the rotating surface and let it dissolve
          // into the shading instead of ending at the outline.
          const inset = (edge - abs(i * pitch)) / radius
          const bend = inset * inset * sin(t * 0.65 + x * 2) * 1.6
          const seam = clamp(1 - inset * 3) * clamp(1 - abs(y - bend) / (0.045 + inset * 0.35))
          ctx.fillStyle = light[round(clamp(value + (0.83 - value) * seam) * 255)]!
          const size = pitch - 1
          ctx.fillRect(px, py, size, size)
        }
      }
    }
    ctx.globalAlpha = 1
  }

  const observer = new ResizeObserver(resize)
  observer.observe(canvas)
  resize()
  let request = 0
  const tick = (time: number) => {
    request = requestAnimationFrame(tick)
    const mode = state()
    const dt = time - lastFrame
    if (mode === "off") meter = null
    else if (!meter?.canvas.isConnected) {
      meter = canvas.closest(".voice")?.querySelector<HTMLCanvasElement>(".talk-meter")?.getContext("2d") ?? null
    }
    if (mode === lastMode) {
      if (still.matches && mode !== "live") return
      if (document.hidden || dt < 14) return
    }
    if (mode === "live" || input > 0.001 || output > 0.001 || speaking) {
      sample(mode, time, still.matches && mode !== "live" ? Infinity : dt)
    }
    const target = mode === "connecting" && !still.matches ? 1 : 0
    connecting = target + (connecting - target) * exp(-dt / 145)
    if (meter) drawMeter(meter, bands, mode === "connecting", speaking, still.matches ? 0 : time / 1000)
    draw(time)
    lastFrame = time
    lastMode = mode
  }
  request = requestAnimationFrame(tick)
  return () => {
    cancelAnimationFrame(request)
    observer.disconnect()
  }
}

export const DrawVoice = Mount.makeStream(
  "DrawVoice",
  { args: { state: State } },
  (node: HTMLCanvasElement, args, changes) =>
    Stream.unwrap(Effect.gen(function*() {
      const voice = yield* VoiceClient
      let state = args.state
      return Stream.callback<boolean>((queue) =>
        Effect.gen(function*() {
          yield* Effect.acquireRelease(
            Effect.sync(() => runMatrix(node, () => state, voice.spectrum, (active) => Queue.offerUnsafe(queue, active))),
            (stop) => Effect.sync(stop)
          )
          yield* changes.pipe(Stream.runForEach((next) => Effect.sync(() => { state = next.state })))
        })
      )
    }))
)
