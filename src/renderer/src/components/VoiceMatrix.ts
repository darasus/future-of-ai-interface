import { Mount } from "@effect/ui"
import { Effect, Queue, Schema, Stream } from "effect"
import { type Spectrum, VoiceClient } from "../voice/VoiceClient.ts"

const State = Schema.Literals(["off", "connecting", "live"])
type State = typeof State.Type

/** Frequencies sampled across the ribbon, from left to right. */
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
  // Narrow low-frequency bands can fall between analyser bins.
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

const { sin, round, max, min, exp } = Math

const BANDS = 64
const ROWS = 14

// Match native/src/matrix.rs. Cache the shades between the OKLab samples
// so animating the ribbon doesn't allocate a CSS string for every square.
const ramp = [
  0x07080f, 0x132a7c, 0x1f4bff, 0x8aa9f6, 0xfff0dc, 0xffc18e,
  0xff8f2b, 0xf4682c, 0xe8382c, 0xbe332a, 0x952c27, 0x491d1e, 0x07080f
]
const colors = Array.from({ length: (ramp.length - 1) * 64 + 1 }, (_, step) => {
  const index = step / 64
  const i = min(Math.floor(index), ramp.length - 2)
  const channels = [16, 8, 0].map((shift) => {
    const a = (ramp[i]! >> shift) & 255
    const b = (ramp[i + 1]! >> shift) & 255
    return round(a + (b - a) * (index - i))
  })
  return `rgb(${channels.join(",")})`
})

const runMatrix = (
  canvas: HTMLCanvasElement,
  state: () => State,
  read: () => Spectrum,
  reportSpeaking: (active: boolean) => void
) => {
  const ctx = canvas.getContext("2d")
  if (!ctx) return () => undefined

  const still = matchMedia("(prefers-reduced-motion: reduce)")
  let lastFrame = 0
  let lastMode: State | undefined
  let speaking = false
  let lastReply = -Infinity
  let input = 0
  let output = 0
  let connecting = 0
  const bands = new Float32Array(BANDS)
  const resize = () => {
    const scale = min(window.devicePixelRatio, 2)
    const width = round(canvas.clientWidth * scale)
    const height = round(canvas.clientHeight * scale)
    if (canvas.width === width && canvas.height === height) return
    canvas.width = width
    canvas.height = height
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
    const { width, height } = canvas
    if (!width || !height) return
    const t = still.matches ? 0 : time / 1000
    const mic = still.matches ? 0 : input
    const reply = still.matches ? 0 : output
    const pulse = still.matches ? 0 : connecting
    const cell = height / ROWS
    const span = min(12.4, max(7.6, 2.7 * width / height))
    ctx.clearRect(0, 0, width, height)
    for (let col = 0; col < Math.ceil(width / cell); col++) {
      const x = min(1, (col + 0.5) * cell / width)
      const phase = 3.8 + (x - 0.5) * span
      const level = still.matches ? 0 : bands[round(x * (BANDS - 1))]!
      const center = 0.5
        + 0.155 * sin(phase - 0.41 * t - 0.2)
        + 0.05 * sin(2.35 * phase + 0.31 * t - 2.45)
        + 0.04 * pulse * sin(phase - 3 * t)
      const half = 0.28 + 0.02 * sin(phase - 0.3 * t) + 0.065 * level
      const top = max(0, center - half - 0.055 * mic)
      const bottom = min(1, center + half + 0.055 * reply)

      // Round the shared edges in device pixels to avoid seams at any scale.
      const left = round(col * cell)
      const right = round((col + 1) * cell)
      for (let row = 0; row < ROWS; row++) {
        const y = (row + 0.5) / ROWS
        if (y <= top || y >= bottom) continue
        const position = (y - top) / (bottom - top)
        ctx.fillStyle = colors[round(position * (colors.length - 1))]!
        const y0 = round(row * cell)
        ctx.fillRect(left, y0, right - left, round((row + 1) * cell) - y0)
      }
    }
  }

  const redraw = () => draw(performance.now())
  const observer = new ResizeObserver(resize)
  observer.observe(canvas)
  window.addEventListener("resize", resize)
  still.addEventListener("change", redraw)
  resize()
  let request = 0
  const tick = (time: number) => {
    request = requestAnimationFrame(tick)
    const mode = state()
    const dt = time - lastFrame
    if (mode === lastMode) {
      if (still.matches && mode !== "live") return
      if (document.hidden || dt < (mode === "off" ? 30 : 14)) return
    }
    if (mode === "live" || input > 0.001 || output > 0.001 || speaking) {
      sample(mode, time, still.matches && mode !== "live" ? Infinity : dt)
    }
    const target = mode === "connecting" && !still.matches ? 1 : 0
    connecting = target + (connecting - target) * exp(-dt / 145)
    if (!still.matches) draw(time)
    lastFrame = time
    lastMode = mode
  }
  request = requestAnimationFrame(tick)
  return () => {
    cancelAnimationFrame(request)
    observer.disconnect()
    window.removeEventListener("resize", resize)
    still.removeEventListener("change", redraw)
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
