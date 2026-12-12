import { Command, Component, Mount, Subscription, UiSchema } from "@effect/ui"
import { Html, HtmlSubscription } from "@effect/ui/html"
import { Effect, Layer, Schema, Stream } from "effect"
import { appEvent } from "../services/Bridge.ts"
import { VoiceClient, type VoiceEvent } from "../voice/VoiceClient.ts"
import { Icon } from "./icons.ts"
import { RollTranscript } from "./mounts.ts"
import { DrawVoice } from "./VoiceMatrix.ts"

const Role = Schema.Literals(["user", "assistant"])

export const VoiceOrbMessage = UiSchema.TaggedEnum({
  ClickedOrb: {},
  Speaking: { active: Schema.Boolean },
  PressedSpace: {},
  HeldSpace: {},
  SucceededStartVoice: {},
  FailedStartVoice: { reason: Schema.String },
  OpenedMicrophone: {},
  StartedSession: {},
  Heard: { role: Role, delta: Schema.String },
  UsedTool: { name: Schema.String },
  AskedToShow: { threadId: Schema.NullOr(Schema.String) },
  EndedSession: { reason: Schema.NullOr(Schema.String) },
  ClickedDismiss: {}
})

/** What the conversation asks of the rest of the window. */
export const VoiceOrbEvents = UiSchema.TaggedEnum({
  Toggled: { setup: Schema.Boolean },
  /** Put this thread on screen, or the list when there is none. */
  RequestedShow: { threadId: Schema.NullOr(Schema.String) }
})

export class StartVoice extends Command.Service<StartVoice>()(
  "voice/StartVoice",
  { success: VoiceOrbMessage }
) {
  static readonly layer = this.toLayer(
    Effect.gen(function*() {
      const voice = yield* VoiceClient
      return () =>
        voice.start.pipe(
          Effect.match({
            onSuccess: () => VoiceOrbMessage.SucceededStartVoice(),
            onFailure: (error) => VoiceOrbMessage.FailedStartVoice({ reason: error.message })
          })
        )
    })
  )
}

export class StopVoice extends Command.Service<StopVoice>()("voice/StopVoice", {}) {
  static readonly layer = this.toLayer(
    Effect.gen(function*() {
      const voice = yield* VoiceClient
      return () => voice.stop
    })
  )
}

const toMessage = (event: VoiceEvent) => {
  switch (event._tag) {
    case "Listening":
      return VoiceOrbMessage.OpenedMicrophone()
    case "Started":
      return VoiceOrbMessage.StartedSession()
    case "Heard":
      return VoiceOrbMessage.Heard({ role: event.role, delta: event.delta })
    case "UsedTool":
      return VoiceOrbMessage.UsedTool({ name: event.name })
    case "Show":
      return VoiceOrbMessage.AskedToShow({ threadId: event.threadId })
    case "Ended":
      return VoiceOrbMessage.EndedSession({ reason: event.reason })
  }
}

const toolLabels: Record<string, string> = {
  start_thread: "Starting a thread",
  list_threads: "Looking at the board",
  read_thread: "Reading a thread",
  message_thread: "Messaging a thread",
  stop_thread: "Stopping a thread",
  answer_approval: "Sending decision",
  answer_question: "Sending answer",
  app_update: "Checking updates",
  set_permissions: "Setting permissions",
  set_intelligence: "Choosing a model",
  open_thread: "Opening a thread",
  close_thread: "Back to the list",
  delete_threads: "Deleting threads",
  find_project: "Finding the project",
  remember: "Remembering",
  forget: "Forgetting",
  thread_changes: "Looking at the changes",
  answer_plan: "Sending decision",
  set_budget: "Setting budget",
  undo_thread: "Undoing changes"
}

/**
 * Keeps the conversation told which thread the window is showing, for as long
 * as the voice display is on screen, which is always.
 */
const TrackScreen = Mount.makeStream(
  "TrackScreen",
  { args: { threadId: Schema.NullOr(Schema.String) } },
  (_node: HTMLElement, args, changes) =>
    Stream.unwrap(
      Effect.gen(function*() {
        const voice = yield* VoiceClient
        yield* voice.show(args.threadId)
        return changes.pipe(Stream.tap((next) => voice.show(next.threadId)), Stream.drain)
      })
    )
)

/** How much of the conversation is kept for the running line. */
const MAX_LINES = 6
const SHOWN_WORDS = 48

const VoiceOrbDef = Html.component({
  name: "VoiceOrb",
  /** The thread open in the window, or `null` when the list or settings is showing. */
  props: Schema.Struct({
    openThreadId: Schema.NullOr(Schema.String),
    needsKey: Schema.Boolean,
    settingsOpen: Schema.Boolean
  }),
  model: Schema.Struct({
    speaking: Schema.Boolean,
    state: Schema.Literals(["off", "connecting", "live"]),
    // Each stretch of speech keeps its number, so its words keep their place
    // in the running line as older stretches drop off the front.
    lines: Schema.Array(Schema.Struct({ id: Schema.Number, role: Role, text: Schema.String })),
    spoken: Schema.Number,
    activity: Schema.String,
    error: Schema.NullOr(Schema.String)
  }),
  message: VoiceOrbMessage,
  events: VoiceOrbEvents
})

/** Starts a conversation, or ends the one in progress. A click and Space both do this. */
const toggle = VoiceOrbDef.update(($) => {
  if ($.model.state !== "off") {
    return $.evolve({ state: "off" as const }).emit(VoiceOrbEvents.Toggled({ setup: false })).run(StopVoice.make())
  }
  if ($.props.needsKey) return $.emit(VoiceOrbEvents.Toggled({ setup: true }))
  return $.evolve({ state: "connecting" as const, speaking: false, error: null, lines: [], activity: "" })
    .emit(VoiceOrbEvents.Toggled({ setup: false }))
    .run(StartVoice.make())
})

export const VoiceOrbNoDeps = VoiceOrbDef.make({
  init: () => ({ speaking: false, state: "off" as const, lines: [], spoken: 0, activity: "", error: null }),
  update: {
    ClickedOrb: toggle,
    Speaking: ($, { active }) => $.evolve({ speaking: active }),
    PressedSpace: toggle,
    // Holding the key changes nothing. It is still a message, so that the
    // repeats are cancelled too and do not press whichever button has focus.
    HeldSpace: ($) => $.model,
    SucceededStartVoice: ($) => $.model,
    FailedStartVoice: ($, { reason }) => $.evolve({ state: "off" as const, error: reason }),
    // Being heard is what "live" means to the person talking. The other side
    // may still be connecting; what they say until then is kept for it.
    OpenedMicrophone: ($) => $.evolve({ state: "live" as const }),
    // Only the microphone event confirms that a person can be heard.
    StartedSession: ($) => $.model,
    Heard: ($, { delta, role }) => {
      const last = $.model.lines.at(-1)
      const lines = last?.role === role
        ? [...$.model.lines.slice(0, -1), { ...last, text: last.text + delta }]
        : [...$.model.lines, { id: $.model.spoken, role, text: delta.trimStart() }]
      return $.evolve({
        lines: lines.slice(-MAX_LINES),
        spoken: last?.role === role ? $.model.spoken : $.model.spoken + 1,
        activity: ""
      })
    },
    UsedTool: ($, { name }) => $.evolve({ activity: toolLabels[name] ?? "Working" }),
    AskedToShow: ($, { threadId }) => $.emit(VoiceOrbEvents.RequestedShow({ threadId })),
    EndedSession: ($, { reason }) => $.evolve({ state: "off" as const, error: reason, activity: "" }),
    ClickedDismiss: ($) => $.evolve({ error: null })
  },
  subscriptions: ({ model }) => [
    // Space talks from anywhere in the window, except while typing in a field.
    // Its default is cancelled, so a focused button is not pressed as well.
    HtmlSubscription.onDocument(
      "keydown",
      ({ alt, ctrl, editable, key, meta, repeat }) =>
        key !== " " || editable || alt || ctrl || meta
          ? undefined
          : repeat
          ? VoiceOrbMessage.HeldSpace()
          : VoiceOrbMessage.PressedSpace(),
      { preventDefault: true }
    ),
    // The shortcut that works from any app does what Space does here.
    Subscription.make("shortcut", appEvent("ToggleVoice").pipe(Stream.map(() => VoiceOrbMessage.PressedSpace()))),
    // The session's events are heard for as long as a session is wanted.
    model.state !== "off" &&
    Subscription.make(
      "voice",
      Stream.unwrap(VoiceClient.use((voice) => Effect.succeed(voice.events))).pipe(Stream.map(toMessage))
    )
  ],
  view: (h, model) => {
    // The conversation as one run of words. A word keeps its key while the
    // speaker is still on it, so only words that are new fade in.
    const words = model.lines.flatMap((line) =>
      line.text.split(/\s+/).filter((word) => word !== "").map((word, index) => ({
        key: `${line.id}-${index}`,
        role: line.role,
        word
      }))
    ).slice(-SHOWN_WORDS)
    const idle = model.state === "off"
    const setup = idle && h.props.needsKey
    const addingKey = setup && h.props.settingsOpen
    const action = setup ? "Set up voice" : idle ? "Start talking" : model.state === "connecting" ? "Cancel" : "Stop talking"
    const label = idle
      ? action
      : model.state === "connecting"
      ? "Connecting"
      : model.speaking
      ? "Speaking"
      : model.activity || "Listening"
    return h.div.class("voice", `is-${model.state}`, !idle && model.speaking && "is-speaking")
      .onMount(TrackScreen({ threadId: h.props.openThreadId }).pipe(Mount.map((never) => never)))
      .children(
        h.button.class("voice-screen").attrs({
          type: "button", tabindex: "-1", "aria-label": action, "aria-keyshortcuts": "Space"
        }).disabled(addingKey).on("click", VoiceOrbMessage.ClickedOrb()).children(
          h.canvas.class("voice-matrix").onMount(
            DrawVoice({ state: model.state }).pipe(Mount.map((active) => VoiceOrbMessage.Speaking({ active })))
          )
        ),
        !idle && words.length > 0 &&
          h.div.class("ticker").attrs({ role: "log", "aria-live": "off", "aria-label": "Conversation" }).children(
            h.div.class("ticker-run").onMount(RollTranscript({}).pipe(Mount.map((never) => never))).children(
              ...words.map((entry) => h.span.key(entry.key).class("word", `is-${entry.role}`).children(`${entry.word} `))
            )
          ),
        addingKey
          ? h.p.class("setup-hint").children("Save your OpenAI API key to enable voice.")
          : h.button.class("talk", label === model.activity && "is-working").attrs({
            type: "button", "aria-label": idle ? action : `${label}, ${action}`, "aria-keyshortcuts": "Space"
          }).on("click", VoiceOrbMessage.ClickedOrb()).children(
            h.span.class("talk-symbol").attr("aria-hidden", "true").children(
              Icon(h, "mic"),
              h.canvas.class("talk-meter").attrs({ width: "27", height: "27" })
            ),
            h.span.class("talk-label").attr("role", "status").children(h.span.key(label).children(label)),
            h.kbd.class("talk-key").children(Icon(h, "stop"), h.span("Space"))
          ),
        model.error !== null && h.div.class("voice-error").attrs({ role: "alert", title: model.error }).children(
          h.p(model.error),
          h.button.class("icon-btn").attrs({ type: "button", "aria-label": "Dismiss" })
            .on("click", VoiceOrbMessage.ClickedDismiss()).children(Icon(h, "close"))
        )
      )
  }
})

export const VoiceOrb = VoiceOrbNoDeps.pipe(
  Component.provide(
    Layer.mergeAll(StartVoice.layer, StopVoice.layer).pipe(Layer.provideMerge(VoiceClient.layer))
  )
)
