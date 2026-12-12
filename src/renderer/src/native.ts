import { Effect, Layer, ManagedRuntime, Stream } from "effect"
import { VoiceClient } from "./voice/VoiceClient.ts"
import { Bridge } from "./services/Bridge.ts"

type Command = { name: string; payload?: unknown }
interface Engine {
  send(value: unknown): void
  listen(handler: (command: Command) => void): void
}
declare global {
  interface Window { nativeEngine?: Engine }
}

// No HTML is mounted in engine mode. Keep the existing microphone worklet,
// WebRTC peer and permission checks alive when GPUI changes panels.
export async function run(engine: Engine) {
  const runtime = ManagedRuntime.make(VoiceClient.layer.pipe(Layer.provide(Bridge.layer)))
  const voice = await runtime.runPromise(VoiceClient.use((client) => Effect.succeed(client)))
  const { send } = engine
  let sampling = false
  let generation = 0
  const reads = new Map<string, number>()
  window.fai.subscribe(send)
  runtime.runFork(voice.events.pipe(Stream.runForEach((event) => Effect.sync(() => {
    if (event._tag === "Ended") sampling = false
    if (event._tag === "Listening") sampling = true
    send(event)
  }))))
  setInterval(() => {
    if (!sampling) return
    const { input, output, binHz } = voice.spectrum()
    if (!binHz) return
    const count = Math.ceil(5000 / binHz) + 2
    send({ _tag: "Spectrum", binHz, input: Array.from(input?.subarray(0, count) ?? []),
      output: Array.from(output?.subarray(0, count) ?? []) })
  }, 33)
  document.documentElement.toggleAttribute("data-native-focus", true)
  engine.listen(async ({ name, payload }) => {
    if (name === "focus") {
      document.documentElement.toggleAttribute("data-native-focus", payload === true)
    } else if (name === "start") {
      const current = ++generation
      await runtime.runPromise(voice.start.pipe(Effect.catch((error) =>
        Effect.sync(() => {
          if (current === generation) send({ _tag: "Ended", reason: error.message })
        })
      )))
    } else if (name === "stop") {
      generation++
      sampling = false
      await runtime.runPromise(voice.stop)
    } else if (name === "show") {
      await runtime.runPromise(voice.show(typeof payload === "string" ? payload : null))
    } else {
      // Switching threads or files can leave a slower read in flight. Only
      // the latest read of each kind can still belong to the visible panel.
      const read = name === "threads.get" || name === "artifacts.read"
      const revision = (reads.get(name) ?? 0) + 1
      if (read) reads.set(name, revision)
      const reply = await window.fai.invoke(name, payload)
      if (read && reads.get(name) !== revision) return
      send({ _tag: "Reply", name, ...(read ? { request: payload } : {}), ...reply })
    }
  })
  send({ _tag: "Ready" })
}
