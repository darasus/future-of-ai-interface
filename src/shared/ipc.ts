import { Schema } from "effect"
import {
  Account,
  Intelligence,
  Provider,
  ArtifactContent,
  InputSource,
  MemoryNote,
  PermissionMode,
  Project,
  Recap,
  Settings,
  SettingsPatch,
  Thread,
  ThreadChanges,
  ThreadSummary,
  ThreadUndo,
  UpdateMode,
  UpdateStatus
} from "./domain.ts"

export const RPC_CHANNEL = "fai:rpc"
export const EVENT_CHANNEL = "fai:event"

const rpc = <P extends Schema.Top, S extends Schema.Top>(payload: P, success: S) => ({ payload, success })

const ThreadRef = Schema.Struct({ id: Schema.String })
const ArtifactRef = Schema.Struct({ threadId: Schema.String, artifactId: Schema.String })

/**
 * Every request the renderer can make of the main process. The main process
 * decodes each payload with its Schema before a handler sees it.
 */
export const Rpcs = {
  "threads.list": rpc(Schema.Void, Schema.Array(ThreadSummary)),
  "threads.get": rpc(ThreadRef, Schema.NullOr(Thread)),
  "threads.create": rpc(
    Schema.Struct({
      provider: Schema.optionalKey(Provider),
      intelligence: Schema.optionalKey(Intelligence),
      prompt: Schema.String,
      /** A few words naming the task, written by whoever starts the thread. Without one the prompt's first line is used. */
      title: Schema.optionalKey(Schema.String),
      cwd: Schema.NullOr(Schema.String),
      model: Schema.NullOr(Schema.String),
      permissionMode: Schema.NullOr(PermissionMode),
      source: InputSource,
      /** Send a picture of the screen with the task. */
      screenshot: Schema.optionalKey(Schema.Boolean),
      /** Work in a copy of the repository made for this thread, whether or not anyone else is in it. */
      separate: Schema.optionalKey(Schema.Boolean),
      /** Plan the work and wait to be told to go ahead before changing anything. */
      planFirst: Schema.optionalKey(Schema.Boolean),
      /** The most the thread may spend, in dollars. */
      budgetUsd: Schema.optionalKey(Schema.Number)
    }),
    ThreadSummary
  ),
  "threads.send": rpc(
    Schema.Struct({
      id: Schema.String,
      text: Schema.String,
      source: InputSource,
      screenshot: Schema.optionalKey(Schema.Boolean),
      /** Plan this piece of work and wait to be told to go ahead before changing anything. */
      planFirst: Schema.optionalKey(Schema.Boolean)
    }),
    Schema.Void
  ),
  "threads.changes": rpc(ThreadRef, Schema.NullOr(ThreadChanges)),
  "threads.stop": rpc(ThreadRef, Schema.Void),
  "threads.delete": rpc(ThreadRef, Schema.Void),
  "threads.setMode": rpc(
    Schema.Struct({ id: Schema.String, mode: PermissionMode, source: Schema.optionalKey(InputSource) }),
    Schema.Void
  ),
  "threads.setIntelligence": rpc(
    Schema.Struct({ id: Schema.String, level: Intelligence, source: InputSource }),
    Schema.Void
  ),
  "threads.setModel": rpc(
    Schema.Struct({ id: Schema.String, model: Schema.String, source: Schema.optionalKey(InputSource) }),
    Schema.Void
  ),
  "threads.resolvePermission": rpc(
    Schema.Struct({
      id: Schema.String,
      requestId: Schema.String,
      decision: Schema.Literals(["allow", "always", "deny"]),
      /** Set when the decision was spoken, so the transcript can say so. */
      source: Schema.optionalKey(InputSource)
    }),
    Schema.Void
  ),
  /** Tells a thread waiting on its plan to go ahead, or what to change about it. */
  "threads.answerPlan": rpc(
    Schema.Struct({
      id: Schema.String,
      planId: Schema.String,
      /** `null` to go ahead; otherwise what the user wants changed, in their words. */
      changes: Schema.NullOr(Schema.String),
      source: Schema.optionalKey(InputSource)
    }),
    Schema.Void
  ),
  /** Sets the most a thread may spend, in dollars, or `null` for no limit. */
  "threads.setBudget": rpc(
    Schema.Struct({ id: Schema.String, budgetUsd: Schema.NullOr(Schema.Number), source: Schema.optionalKey(InputSource) }),
    Schema.Void
  ),
  /** Puts back the files a thread's latest request changed, or with `dryRun` says what that would be. */
  "threads.undo": rpc(
    Schema.Struct({ id: Schema.String, dryRun: Schema.Boolean, source: Schema.optionalKey(InputSource) }),
    Schema.NullOr(ThreadUndo)
  ),
  "threads.answerQuestion": rpc(
    Schema.Struct({
      id: Schema.String,
      questionId: Schema.String,
      /** One answer per question asked, in order: an option's label or the user's own words. */
      answers: Schema.Array(Schema.String)
    }),
    Schema.Void
  ),
  "artifacts.read": rpc(ArtifactRef, ArtifactContent),
  "artifacts.reveal": rpc(ArtifactRef, Schema.Void),
  "settings.get": rpc(Schema.Void, Settings),
  "settings.update": rpc(SettingsPatch, Settings),
  "account.get": rpc(Schema.Void, Account),
  "dialog.pickFolder": rpc(Schema.Void, Schema.NullOr(Schema.String)),
  "updates.get": rpc(Schema.Void, UpdateStatus),
  "updates.check": rpc(Schema.Void, Schema.Void),
  "updates.download": rpc(Schema.Void, Schema.Void),
  "updates.install": rpc(Schema.Void, Schema.Void),
  "updates.setMode": rpc(Schema.Struct({ mode: UpdateMode }), Schema.Void),
  /** The projects whose names fit what was said, best first; with nothing said, the most recently changed. */
  "projects.find": rpc(Schema.Struct({ query: Schema.String }), Schema.Array(Project)),
  "memory.list": rpc(Schema.Void, Schema.Array(MemoryNote)),
  "memory.add": rpc(Schema.Struct({ text: Schema.String }), MemoryNote),
  "memory.remove": rpc(Schema.Struct({ id: Schema.String }), Schema.Void),
  "memory.recap": rpc(Schema.Void, Schema.NullOr(Recap)),
  "memory.setRecap": rpc(Schema.Struct({ text: Schema.String }), Schema.Void),
  /** The window says whether a conversation is running, so the app knows when to notify instead. */
  "voice.status": rpc(Schema.Struct({ live: Schema.Boolean }), Schema.Void),
  /** Asked as a conversation is about to start: whether it can, and whether macOS already allows the microphone. */
  "voice.prepare": rpc(
    Schema.Void,
    Schema.Struct({ hasOpenAiKey: Schema.Boolean, microphoneAllowed: Schema.Boolean })
  ),
  /** Starts a conversation. `onScreen` is the thread the window is showing, so it knows from its first word. */
  "voice.connect": rpc(
    Schema.Struct({ sdp: Schema.String, onScreen: Schema.NullOr(Schema.String) }),
    Schema.Struct({ sessionId: Schema.String, sdp: Schema.String })
  )
} as const

export type RpcName = keyof typeof Rpcs
export type RpcPayload<N extends RpcName> = (typeof Rpcs)[N]["payload"]["Type"]
export type RpcSuccess<N extends RpcName> = (typeof Rpcs)[N]["success"]["Type"]

/** What a request resolves with across the IPC boundary. */
export type RpcReply<A> =
  | { readonly ok: true; readonly value: A }
  | { readonly ok: false; readonly error: string }

/** What the main process pushes to the renderer. */
export const AppEvent = Schema.Union([
  Schema.TaggedStruct("Summaries", { summaries: Schema.Array(ThreadSummary) }),
  Schema.TaggedStruct("Thread", { thread: Thread }),
  Schema.TaggedStruct("ThreadDeleted", { id: Schema.String }),
  Schema.TaggedStruct("Account", { account: Account }),
  Schema.TaggedStruct("Update", { status: UpdateStatus }),
  Schema.TaggedStruct("Memories", { memories: Schema.Array(MemoryNote) }),
  /** Put this thread on screen: its notification was clicked. */
  Schema.TaggedStruct("Reveal", { threadId: Schema.String }),
  /** Start or stop the conversation: the global shortcut was pressed. */
  Schema.TaggedStruct("ToggleVoice", {})
])
export type AppEvent = typeof AppEvent.Type

/** The API the preload script exposes on `window.fai`. */
export interface PreloadApi {
  readonly invoke: (name: string, payload: unknown) => Promise<RpcReply<unknown>>
  readonly subscribe: (listener: (event: AppEvent) => void) => () => void
  readonly platform: string
}
