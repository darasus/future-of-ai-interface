import { Mount } from "@effect/ui"
import { Effect, Queue, Schema, Stream } from "effect"
import { type Spectrum, VoiceClient } from "../voice/VoiceClient.ts"

const State = Schema.Literals(["off", "connecting", "live"])
type State = typeof State.Type

/** Frequencies sampled for the ring and its central level indicator. */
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

const { sin, cos, abs, round, max, min, exp } = Math

const BANDS = 64

const runMatrix = (
  canvas: HTMLCanvasElement,
  state: () => State,
  read: () => Spectrum,
  reportSpeaking: (active: boolean) => void
) => {
  const ctx = canvas.getContext("2d")
  if (!ctx) return () => undefined

  const still = matchMedia("(prefers-reduced-motion: reduce)")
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
    const scale = min(window.devicePixelRatio, 2)
    if (canvas.clientWidth === width && canvas.clientHeight === height && canvas.width === round(width * scale)) return
    width = canvas.clientWidth
    height = canvas.clientHeight
    canvas.width = round(width * scale)
    canvas.height = round(height * scale)
    ctx.setTransform(scale, 0, 0, scale, canvas.width / 2, canvas.height / 2)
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

  // Match the native voice ring in a 400-unit square. Each stroke folds
  // over the next so that light collects along the moving edge.
  const draw = (time: number) => {
    if (!width || !height) return
    const t = still.matches ? 0 : time / 1000
    const energy = still.matches ? 0 : max(input, output)
    const [light, shadow] = state() === "live"
      ? speaking ? ["#a5ebff", "#9985ff"] : ["#8cffe2", "#30bad7"]
      : ["#92faff", "#658aff"]
    const scale = height / 400
    ctx.clearRect(-width / 2, -height / 2, width, height)
    const gradient = ctx.createLinearGradient(-90 * scale, -110 * scale, 90 * scale, 110 * scale)
    gradient.addColorStop(0, light)
    gradient.addColorStop(1, shadow)
    ctx.strokeStyle = gradient
    for (let j = -8; j <= 8; j++) {
      const strand = j / 8
      ctx.lineWidth = (j === 0 ? 1.65 : 0.85) * max(0.75, scale)
      ctx.globalAlpha = (j === 0 ? 242 : 30 + (8 - abs(j)) * 5) / 255
      ctx.beginPath()
      for (let i = 0; i < 144; i++) {
        const a = i * 2 * Math.PI / 144
        const phase = a * 2 + t * 0.5
        const fold = sin(phase + strand * 1.35) + 0.6 * cos(a * 3 - t * 0.4 - strand)
        const r = 122 + (10 + energy * 10) * fold + 4 * cos(a + t * 0.38 + strand) +
          connecting * sin(a * 3 - t * 4) * 5
        ctx.lineTo(cos(a) * r * scale, sin(a) * r * scale)
      }
      ctx.closePath()
      ctx.stroke()
    }
    ctx.globalAlpha = 1
    ctx.fillStyle = light
    for (const [i, base] of [10, 26, 40, 22, 10].entries()) {
      const level = still.matches ? 0 : bands[i * 12 + 4]!
      const h = (base + level * 32) * scale
      ctx.beginPath()
      ctx.roundRect(((i - 2) * 10 - 2) * scale, -h / 2, 4 * scale, h, 2 * scale)
      ctx.fill()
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
    draw(time)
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
