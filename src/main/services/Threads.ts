import type { PermissionResult, PermissionUpdate, SDKMessage } from "@anthropic-ai/claude-agent-sdk"
import { Context, Effect, Layer, Option, Predicate, Schema, Stream } from "effect"
import { app } from "electron"
import { randomUUID } from "node:crypto"
import * as fs from "node:fs/promises"
import * as os from "node:os"
import * as path from "node:path"
import {
  type Account,
  type Artifact,
  intelligenceModels,
  type Intelligence,
  type InputSource,
  type Item,
  type PermissionMode,
  type Provider,
  type Question,
  type Thread,
  type ThreadChanges,
  type ThreadSummary,
  type ThreadUndo,
  type Todo,
  type Worktree
} from "../../shared/domain.ts"
import { type AgentSession, openSession, sdkMode } from "./agent.ts"
import { type CodexEvent, type CodexSession, openCodex } from "./codex.ts"
import { Events } from "./Events.ts"
import { Memory } from "./Memory.ts"
import { Projects } from "./Projects.ts"
import { captureScreen, type Shot } from "./screen.ts"
import { SettingsStore } from "./SettingsStore.ts"
import { ThreadStore } from "./ThreadStore.ts"
import { changesIn, createWorktree, removeUntouchedWorktree, repoRoot } from "./worktrees.ts"

// The transcript is mutated in place while a turn streams, then sent to the
// renderer as snapshots.
type Mutable<T> = { -readonly [K in keyof T]: T[K] }
type MutableItem = { [K in Item["_tag"]]: Mutable<Extract<Item, { _tag: K }>> }[Item["_tag"]]
type MutableThread = Omit<Mutable<Thread>, "items" | "artifacts" | "stats" | "todos"> & {
  items: Array<MutableItem>
  artifacts: Array<Mutable<Artifact>>
  todos: Array<Mutable<Todo>>
  stats: Mutable<Thread["stats"]>
}

type Decision = "allow" | "always" | "deny"

export class ThreadError extends Schema.TaggedError<ThreadError>()("ThreadError", {
  message: Schema.String
}) {}

/** A folder as someone would say it: absolute, under `~`, or inside the default folder. */
const resolveFolder = (folder: string, base: string) =>
  folder === "~" || folder.startsWith("~/")
    ? path.join(os.homedir(), folder.slice(1))
    : path.resolve(base, folder)

type Session = AgentSession | CodexSession
const effortFor = (level: Intelligence) => level === "best" ? "xhigh" : level

/** What exists only while the app is running. */
interface Live {
  session: Session | null
  stopping: boolean
  /** The session the user stopped. Whatever it reports after that is not an error. */
  interrupted: Session | null
  /** Streaming assistant items by content-block index of the current message. */
  readonly streaming: Map<number, string>
  /** Streaming assistant items not yet confirmed by a complete message. */
  readonly openText: Array<string>
  readonly pending: Map<string, (decision: Decision) => void>
  /** Questions the agent is waiting on, by item id. `null` means nobody answered. */
  readonly questions: Map<string, (answers: ReadonlyArray<string> | null) => void>
  /** Files a running tool call will write, by tool-use id. */
  readonly writes: Map<string, { readonly path: string; readonly kind: Artifact["kind"] }>
  /** Tasks a running TaskCreate call will add, by tool-use id. */
  readonly creates: Map<string, { readonly content: string; readonly activeForm: string }>
  /**
   * Plans the agent is waiting on, by item id. `null` means go ahead, a string
   * is what the user wants changed, and `undefined` means nobody answered.
   */
  readonly plans: Map<string, (changes: string | null | undefined) => void>
  /**
   * The mode a thread that is planning goes to once its plan is approved. A
   * thread that asked before every step comes back accepting edits: saying
   * "go ahead" to a plan is saying yes to the edits in it. Commands still ask.
   */
  afterPlan: PermissionMode
  /** What the thread had spent before the session now running. A session only counts its own spending. */
  costBase: number
  /** True while the thread is being stopped because it reached its spending limit. */
  overBudget: boolean
  /** True when a session stopped at a limit that has since been raised, so the work carries on. */
  carryOn: boolean
  /** The helper agents now at work, by task id: what each was asked and what it last said it was doing. */
  readonly helpers: Map<string, { readonly description: string; summary: string }>
  /** What the agent has to be told with the next message: that its changes were undone. */
  undoNote: string | null
}

const MAX_TOOL_TEXT = 6_000
const clip = (text: string, max = MAX_TOOL_TEXT) =>
  text.length > max ? `${text.slice(0, max)}\n… ${text.length - max} more characters` : text

const oneLine = (text: string, max = 140) => {
  const line = text.trim().split("\n")[0] ?? ""
  return line.length > max ? `${line.slice(0, max - 1)}…` : line
}

const stringField = (input: Record<string, unknown>, ...keys: ReadonlyArray<string>): string | null => {
  for (const key of keys) {
    const value = input[key]
    if (Predicate.isString(value) && value !== "") return value
  }
  return null
}

const WRITE_TOOLS: Record<string, Artifact["kind"]> = {
  Write: "created",
  Edit: "edited",
  MultiEdit: "edited",
  NotebookEdit: "edited"
}

const toolSummary = (name: string, input: Record<string, unknown>, cwd: string): string => {
  const file = stringField(input, "file_path", "notebook_path", "path")
  switch (name) {
    case "Bash":
      return oneLine(stringField(input, "command") ?? "")
    case "Read":
    case "Write":
    case "Edit":
    case "MultiEdit":
    case "NotebookEdit":
      return file === null ? "" : path.relative(cwd, file) || file
    case "Glob":
    case "Grep":
      return oneLine(stringField(input, "pattern") ?? "")
    case "WebFetch":
      return oneLine(stringField(input, "url") ?? "")
    case "WebSearch":
      return oneLine(stringField(input, "query") ?? "")
    case "Task":
    case "Agent":
      return oneLine(stringField(input, "description", "prompt") ?? "")
    case "TodoWrite":
      return Array.isArray(input.todos) ? `${input.todos.length} tasks` : ""
    default:
      return oneLine(stringField(input, "description", "command", "query", "prompt", "url") ?? "")
  }
}

const resultText = (content: unknown): string => {
  if (Predicate.isString(content)) return content
  if (!Array.isArray(content)) return ""
  return content
    .map((block: unknown) =>
      Predicate.isObject(block) && "text" in block && Predicate.isString(block.text)
        ? block.text
        : Predicate.isObject(block) && "type" in block
        ? `[${String(block.type)}]`
        : ""
    )
    .join("\n")
}

/**
 * The tools an agent keeps its task list with, and the one it looks other
 * tools up with. They are bookkeeping, not steps of the work.
 */
const TASK_TOOLS = new Set(["TodoWrite", "TaskCreate", "TaskUpdate", "TaskList", "TaskGet", "ToolSearch"])

/** The tool an agent asks the user a question with. It is shown as a question, not as a tool call. */
const QUESTION_TOOL = "AskUserQuestion"

/** The tool an agent that was asked to plan first presents its plan with. It is shown as a plan. */
const PLAN_TOOL = "ExitPlanMode"

/** Where Claude Code keeps the plans it writes. They are its notes, not the thread's work. */
const PLANS_FOLDER = path.join(os.homedir(), ".claude", "plans") + path.sep

/** An amount of money as it is written: $2, $2.50, $0.04. */
const money = (usd: number) => {
  const text = usd.toFixed(2)
  return `$${text.endsWith(".00") ? text.slice(0, -3) : text}`
}

/** Claude Code's own wording for a declined step, which the agent takes as the user's and not as an error. */
const DECLINED = "The user doesn't want to proceed with this tool use. The tool use was rejected. " +
  "To tell you how to proceed, the user said:\n"

/** The questions in an AskUserQuestion call, keeping only what is well formed. */
const questionsOf = (input: Record<string, unknown>): Array<Question> =>
  (Array.isArray(input.questions) ? input.questions : []).filter(Predicate.isObject).flatMap(
    (raw: Record<string, unknown>) => {
      const question = stringField(raw, "question")
      if (question === null || question === "") return []
      const options = (Array.isArray(raw.options) ? raw.options : []).filter(Predicate.isObject).flatMap(
        (option: Record<string, unknown>) => {
          const label = stringField(option, "label")
          return label === null ? [] : [{ label, description: stringField(option, "description") ?? "" }]
        }
      )
      return [{ question, header: stringField(raw, "header") ?? "", options, multiSelect: raw.multiSelect === true }]
    }
  )

const todoStatus = (value: unknown): Todo["status"] =>
  value === "in_progress" || value === "completed" ? value : "pending"

type TasksItem = Extract<MutableItem, { _tag: "Tasks" }>

/**
 * The task list of the turn in progress: the one since the user's latest
 * message. With `create`, a turn that has none yet gets one, placed in the
 * conversation where the agent started on it.
 */
const turnTasks = (thread: MutableThread, create: boolean): TasksItem | null => {
  const lastUser = thread.items.findLastIndex((item) => item._tag === "User")
  const found = thread.items.findLast((item, index) => index > lastUser && item._tag === "Tasks")
  if (found?._tag === "Tasks") return found
  if (!create) return null
  const item: TasksItem = { _tag: "Tasks", id: `tasks-${randomUUID()}`, todos: [], at: Date.now() }
  thread.items.push(item)
  return item
}

/** The newest task list holding a task. An id can come round again in a later turn, so the newest wins. */
const tasksHolding = (thread: MutableThread, id: string | null): TasksItem | null => {
  const found = thread.items.findLast((item) => item._tag === "Tasks" && item.todos.some((todo) => todo.id === id))
  return found?._tag === "Tasks" ? found : null
}

/** `thread.todos` is what the thread is on now: the latest turn's list. The board and the voice read it. */
const mirrorTasks = (thread: MutableThread) => {
  const latest = thread.items.findLast((item) => item._tag === "Tasks")
  thread.todos = latest?._tag === "Tasks" ? latest.todos.map((todo) => ({ ...todo })) : []
}

/** Applies a task-tool call to the turn's list. `TaskCreate` waits for its result, which carries the id. */
const applyTaskTool = (
  thread: MutableThread,
  live: Live,
  toolUseId: string,
  name: string,
  input: Record<string, unknown>
) => {
  if (name === "TodoWrite" && Array.isArray(input.todos)) {
    // This tool rewrites the whole list each time, so it is this turn's list.
    turnTasks(thread, true)!.todos = input.todos.filter(Predicate.isObject).map((todo: Record<string, unknown>, index) => {
      const content = Predicate.isString(todo.content) ? todo.content : ""
      return {
        id: String(index + 1),
        content,
        activeForm: Predicate.isString(todo.activeForm) && todo.activeForm !== "" ? todo.activeForm : content,
        status: todoStatus(todo.status)
      }
    })
    mirrorTasks(thread)
  } else if (name === "TaskCreate") {
    const content = stringField(input, "subject") ?? ""
    live.creates.set(toolUseId, { content, activeForm: stringField(input, "activeForm") ?? content })
  } else if (name === "TaskUpdate") {
    const id = stringField(input, "taskId")
    const holder = tasksHolding(thread, id)
    if (holder === null) return
    if (input.status === "deleted") {
      holder.todos = holder.todos.filter((todo) => todo.id !== id)
      // A list with nothing left on it is not worth a place in the conversation.
      if (holder.todos.length === 0) thread.items = thread.items.filter((item) => item !== holder)
    } else {
      const content = stringField(input, "subject")
      holder.todos = holder.todos.map((todo) =>
        todo.id !== id ? todo : {
          id: todo.id,
          content: content ?? todo.content,
          activeForm: stringField(input, "activeForm") ?? (content ?? todo.activeForm),
          status: input.status === undefined ? todo.status : todoStatus(input.status)
        }
      )
    }
    mirrorTasks(thread)
  }
}

/** The longest title a row shows comfortably. */
const MAX_TITLE = 60

/**
 * A thread's name in the list. The voice assistant writes one when it starts
 * the thread; it is tidied here, because a model now and then wraps a title in
 * quotes or ends it like a sentence. Without one, the task's first line stands in.
 */
/** What the person asked to have remembered, as part of an agent's briefing. Empty when there is nothing. */
const standingInstructions = (notes: ReadonlyArray<string>) =>
  notes.length === 0
    ? ""
    : "The person you work for asked for the following to be remembered. Treat each as a standing instruction " +
      "or a fact about them and their setup, and follow it unless this task says otherwise:\n" +
      notes.map((note) => `- ${note}`).join("\n")

/** What an agent with its own working copy has to know about where it is. */
const worktreeBriefing = (worktree: Worktree | null) =>
  worktree === null
    ? ""
    : `You are working in your own copy of the repository at ${worktree.repo}: a git worktree at ${worktree.path}, ` +
      `on the branch ${worktree.branch}, made for this task from commit ${worktree.base.slice(0, 10)}. Someone else ` +
      "may be working in the original folder at the same time, so make every change here and never edit files, " +
      "switch branches or run git commands that change things in the original folder. Commit your work on this " +
      "branch when it is done or when you are asked to. Do not push, merge or open a pull request unless asked."

/** What the agent is told when a picture of the screen comes with a message. */
const SCREEN_NOTE = "\n\n[A picture of the person's screen, taken as they said this, is attached. It is what they mean by \"this\" or \"my screen\".]"

/** Takes the picture a message asked for, or fails with a sentence that can be read out. */
const shoot = Effect.tryPromise({
  try: captureScreen,
  catch: (error) => new ThreadError({ message: error instanceof Error ? error.message : "The screen could not be captured." })
})

const titleOf = (prompt: string, given: string | undefined) => {
  const tidy = (given ?? "").replace(/\s+/g, " ").trim().replace(/^["'“‘`]+|["'”’`]+$/g, "").replace(/[.:;,]+$/, "").trim()
  return oneLine(tidy, MAX_TITLE) || oneLine(prompt, 72) || "New thread"
}

const summaryOf = (thread: MutableThread, helpers: ReadonlyArray<string> = []): ThreadSummary => {
  let preview = ""
  let activity = ""
  let pendingPermissions = 0
  let pendingQuestions = 0
  let pendingPlans = 0
  let messages = 0
  for (const item of thread.items) {
    if (item._tag === "Assistant" || item._tag === "User") {
      messages++
      if (item.text.trim() !== "") preview = item.text
    }
    if (item._tag === "Permission" && item.status === "pending") pendingPermissions++
    if (item._tag === "Question" && item.status === "pending") pendingQuestions++
    if (item._tag === "Plan" && item.status === "pending") pendingPlans++
  }
  if (thread.status === "waiting") {
    activity = pendingQuestions > 0
      ? "Has a question for you"
      : pendingPlans > 0
      ? "Has a plan for you"
      : "Needs your approval"
  } else if (thread.status === "running") {
    const last = thread.items.at(-1)
    const current = thread.todos.find((todo) => todo.status === "in_progress")
    // What the agent says it is doing beats the name of the tool it is using.
    activity = current !== undefined
      ? current.activeForm
      : helpers.length > 0
      ? helpers[0]!
      : last?._tag === "Tool" && last.status === "running"
      ? `${last.name} ${last.summary}`.trim()
      : last?._tag === "Assistant" && last.streaming
      ? "Writing"
      : "Thinking"
  }
  const { items: _items, ...rest } = thread
  // The board shows plain text, so the common Markdown marks are dropped.
  const plain = preview.replace(/[`*_#>]+/g, "").replace(/\s+/g, " ")
  return {
    ...rest,
    preview: oneLine(plain, 220),
    activity,
    pendingPermissions,
    pendingQuestions,
    pendingPlans,
    helpers,
    messages
  }
}

export class Threads extends Context.Service<Threads, {
  readonly list: Effect.Effect<ReadonlyArray<ThreadSummary>>
  get(id: string): Effect.Effect<Thread | null>
  create(input: {
    readonly provider?: Provider
    readonly intelligence?: Intelligence
    readonly prompt: string
    readonly title?: string
    readonly cwd: string | null
    readonly model: string | null
    readonly permissionMode: PermissionMode | null
    readonly source: InputSource
    readonly screenshot?: boolean
    readonly separate?: boolean
    readonly planFirst?: boolean
    readonly budgetUsd?: number
  }): Effect.Effect<ThreadSummary, ThreadError>
  /**
   * Sends a thread a message, with a picture of the screen when `screenshot`
   * is set. With `planFirst` it plans the work and waits to be told to go ahead.
   */
  send(
    id: string,
    text: string,
    source: InputSource,
    screenshot?: boolean,
    planFirst?: boolean
  ): Effect.Effect<void, ThreadError>
  /** Tells a thread waiting on its plan to go ahead (`null`) or what to change about it. */
  answerPlan(id: string, planId: string, changes: string | null, source: InputSource): Effect.Effect<void>
  /** Sets the most a thread may spend, in dollars, or `null` for no limit. */
  setBudget(id: string, budgetUsd: number | null, source: InputSource): Effect.Effect<void, ThreadError>
  /**
   * Puts back the files the thread's latest request changed, or with `dryRun`
   * only says what that would be. `null` when there is no such thread.
   */
  undo(id: string, dryRun: boolean, source: InputSource): Effect.Effect<ThreadUndo | null>
  /** What a thread has changed in its repository, or `null` when there is no such thread. */
  changes(id: string): Effect.Effect<ThreadChanges | null>
  stop(id: string): Effect.Effect<void>
  remove(id: string): Effect.Effect<void>
  setMode(id: string, mode: PermissionMode, source: InputSource): Effect.Effect<void>
  resolvePermission(id: string, requestId: string, decision: Decision, source: InputSource): Effect.Effect<void>
  /** Gives a waiting thread the user's answers to what it asked, one per question, in order. */
  answerQuestion(id: string, questionId: string, answers: ReadonlyArray<string>): Effect.Effect<void>
  artifact(threadId: string, artifactId: string): Effect.Effect<Artifact | null>
  /** The folder a thread works in, or `null` when there is no such thread. */
  cwd(threadId: string): Effect.Effect<string | null>
  /** Changes the Claude model or the effort on the next Codex turn. */
  setIntelligence(id: string, level: Intelligence, source: InputSource): Effect.Effect<void>
  setModel(id: string, model: string, source: InputSource): Effect.Effect<void>
  readonly account: Effect.Effect<Account>
}>()("fai/main/Threads") {
  static readonly layer = Layer.effect(
    Threads,
    Effect.gen(function*() {
      const store = yield* ThreadStore
      const settings = yield* SettingsStore
      const events = yield* Events
      const projects = yield* Projects
      const memory = yield* Memory
      const scope = yield* Effect.scope

      const threads = new Map<string, MutableThread>()
      const lives = new Map<string, Live>()
      const dirty = new Set<string>()
      const unsaved = new Set<string>()
      let summariesDirty = false
      let account: Account = { state: "unknown", detail: "", claudeVersion: "" }

      const liveOf = (id: string): Live => {
        let live = lives.get(id)
        if (!live) {
          live = {
            session: null,
            stopping: false,
            interrupted: null,
            streaming: new Map(),
            openText: [],
            pending: new Map(),
            questions: new Map(),
            writes: new Map(),
            creates: new Map(),
            plans: new Map(),
            afterPlan: "acceptEdits",
            costBase: 0,
            overBudget: false,
            carryOn: false,
            helpers: new Map(),
            undoNote: null
          }
          lives.set(id, live)
        }
        return live
      }

      const touch = (thread: MutableThread) => {
        thread.updatedAt = Date.now()
        dirty.add(thread.id)
        unsaved.add(thread.id)
        summariesDirty = true
      }

      /** What a thread's helper agents are doing, one line each. */
      const helperLines = (id: string) =>
        [...(lives.get(id)?.helpers.values() ?? [])].map((helper) =>
          helper.summary === "" ? helper.description : `${helper.description}: ${helper.summary}`
        )

      const summarize = (thread: MutableThread) => summaryOf(thread, helperLines(thread.id))

      const summaries = () =>
        [...threads.values()].sort((a, b) => b.updatedAt - a.updatedAt).map(summarize)

      const snapshot = (thread: MutableThread): Thread => ({
        ...thread,
        items: thread.items.map((item) => ({ ...item })),
        artifacts: thread.artifacts.map((artifact) => ({ ...artifact })),
        todos: thread.todos.map((todo) => ({ ...todo })),
        stats: { ...thread.stats }
      })

      const notice = (thread: MutableThread, level: "info" | "error", text: string) => {
        thread.items.push({ _tag: "Notice", id: randomUUID(), level, text, at: Date.now() })
      }

      const setAccount = (next: Account) => {
        account = next
        events.publish({ _tag: "Account", account })
      }

      // ---------------------------------------------------------------------
      // Restore what the last run saved
      // ---------------------------------------------------------------------

      for (const saved of yield* store.all) {
        const thread = structuredClone(saved) as MutableThread
        // A turn that was running when the app closed is gone.
        const interrupted = thread.status === "running" || thread.status === "waiting"
        for (const item of thread.items) {
          if (item._tag === "Assistant") item.streaming = false
          if (item._tag === "Tool" && item.status === "running") item.status = "error"
          if (item._tag === "Permission" && item.status === "pending") item.status = "denied"
          if (item._tag === "Question" && item.status === "pending") item.status = "unanswered"
          if (item._tag === "Plan" && item.status === "pending") item.status = "dropped"
        }
        // Threads saved before task lists lived in the conversation have one
        // loose list. It belongs to their latest turn.
        if (thread.todos.length > 0 && !thread.items.some((item) => item._tag === "Tasks")) {
          const lastUser = thread.items.findLastIndex((item) => item._tag === "User")
          thread.items.splice(lastUser + 1, 0, {
            _tag: "Tasks",
            id: `tasks-${thread.id}`,
            todos: thread.todos.map((todo) => ({ ...todo })),
            at: thread.items[lastUser]?.at ?? thread.createdAt
          })
        }
        if (interrupted) {
          thread.status = "error"
          notice(thread, "info", "This turn was interrupted when the app closed. Send a message to continue.")
          unsaved.add(thread.id)
        }
        threads.set(thread.id, thread)
      }

      // ---------------------------------------------------------------------
      // Publish and persist on a short timer, so streaming stays cheap
      // ---------------------------------------------------------------------

      const flush = Effect.sync(() => {
        for (const id of dirty) {
          const thread = threads.get(id)
          if (thread) events.publish({ _tag: "Thread", thread: snapshot(thread) })
        }
        dirty.clear()
        if (summariesDirty) {
          summariesDirty = false
          events.publish({ _tag: "Summaries", summaries: summaries() })
        }
      })

      const save = Effect.gen(function*() {
        const ids = [...unsaved]
        unsaved.clear()
        for (const id of ids) {
          const thread = threads.get(id)
          if (thread) yield* store.save(snapshot(thread))
        }
      })

      yield* flush.pipe(Effect.delay("60 millis"), Effect.forever, Effect.forkScoped)
      yield* save.pipe(Effect.delay("1500 millis"), Effect.forever, Effect.forkScoped)
      yield* Effect.addFinalizer(() =>
        Effect.gen(function*() {
          for (const live of lives.values()) live.session?.query.close()
          yield* save
        })
      )

      // ---------------------------------------------------------------------
      // Turning the agent's messages into the transcript
      // ---------------------------------------------------------------------

      const finishStreaming = (thread: MutableThread, live: Live) => {
        for (const item of thread.items) {
          if (item._tag === "Assistant" && item.streaming) item.streaming = false
        }
        live.streaming.clear()
        live.openText.length = 0
      }

      const recordArtifact = (thread: MutableThread, file: string, kind: Artifact["kind"]) => {
        const absolute = path.resolve(thread.cwd, file)
        const existing = thread.artifacts.find((artifact) => artifact.path === absolute)
        if (existing) {
          existing.edits++
          existing.updatedAt = Date.now()
          return
        }
        thread.artifacts.push({
          id: randomUUID(),
          path: absolute,
          relPath: path.relative(thread.cwd, absolute) || path.basename(absolute),
          kind,
          edits: 1,
          updatedAt: Date.now()
        })
      }

      const handleCodex = (thread: MutableThread, live: Live, event: CodexEvent) => {
        switch (event.type) {
          case "session":
            thread.sessionId = event.id
            if (event.model) thread.model = event.model
            break
          case "text": {
            const item = thread.items.findLast((item) => item.id === event.id)
            if (item?._tag === "Assistant") {
              item.text = event.delta ? item.text + event.text : event.text
              item.streaming = event.delta
            } else if (event.text) {
              thread.items.push({ _tag: "Assistant", id: event.id, text: event.text, streaming: event.delta, at: Date.now() })
            }
            break
          }
          case "tool": {
            const item = thread.items.findLast((item) => item.id === event.id)
            const details = {
              summary: toolSummary(event.name, event.input, thread.cwd),
              input: clip(JSON.stringify(event.input, null, 2)),
              output: event.output === null ? null : clip(event.output),
              status: event.status
            }
            if (item?._tag === "Tool") Object.assign(item, details)
            else thread.items.push({ _tag: "Tool", id: event.id, name: event.name, ...details, at: Date.now() })
            break
          }
          case "tasks":
            turnTasks(thread, true)!.todos = event.todos
            mirrorTasks(thread)
            break
          case "file":
            recordArtifact(thread, event.path, event.kind)
            break
          case "turn":
            finishStreaming(thread, live)
            thread.stats.turns++
            thread.stats.durationMs += event.durationMs
            break
        }
        touch(thread)
      }

      const limitReached = (thread: MutableThread) =>
        `Stopped at its spending limit of ${money(thread.budgetUsd ?? 0)}, having spent about ` +
        `${money(thread.stats.costUsd)}. Raise the limit to let it continue.`

      const handle = (thread: MutableThread, live: Live, session: AgentSession, message: SDKMessage) => {
        switch (message.type) {
          case "system": {
            if (message.subtype === "init") {
              thread.sessionId = message.session_id
              setAccount({
                state: message.apiKeySource === "none" ? "subscription" : "apiKey",
                detail: message.apiKeySource === "none" ? account.detail : message.apiKeySource,
                claudeVersion: message.claude_code_version
              })
            } else if (message.subtype === "task_started") {
              // Only the agents it hands work to: a shell left running is not a helper.
              if (message.task_type !== undefined && message.task_type !== "local_agent") return
              live.helpers.set(message.task_id, { description: oneLine(message.description, 80), summary: "" })
            } else if (message.subtype === "task_progress") {
              const helper = live.helpers.get(message.task_id)
              if (helper === undefined || message.summary === undefined || message.summary === helper.summary) return
              helper.summary = oneLine(message.summary, 120)
            } else if (message.subtype === "task_notification") {
              if (!live.helpers.delete(message.task_id)) return
            } else {
              return
            }
            break
          }
          case "stream_event": {
            if (message.parent_tool_use_id !== null) return
            const event = message.event
            if (event.type === "message_start") {
              live.streaming.clear()
            } else if (event.type === "content_block_start" && event.content_block.type === "text") {
              const id = randomUUID()
              thread.items.push({ _tag: "Assistant", id, text: "", streaming: true, at: Date.now() })
              live.streaming.set(event.index, id)
              live.openText.push(id)
            } else if (event.type === "content_block_delta" && event.delta.type === "text_delta") {
              const id = live.streaming.get(event.index)
              const item = thread.items.findLast((item) => item.id === id)
              if (item?._tag === "Assistant") item.text += event.delta.text
            } else {
              return
            }
            break
          }
          case "assistant": {
            if (message.parent_tool_use_id !== null) return
            for (const block of message.message.content) {
              if (block.type === "text") {
                const id = live.openText.shift()
                const item = id === undefined ? undefined : thread.items.findLast((item) => item.id === id)
                if (item?._tag === "Assistant") {
                  item.text = block.text
                  item.streaming = false
                } else if (block.text.trim() !== "") {
                  thread.items.push({
                    _tag: "Assistant",
                    id: randomUUID(),
                    text: block.text,
                    streaming: false,
                    at: Date.now()
                  })
                }
              } else if (block.type === "tool_use") {
                const input = Predicate.isObject(block.input) ? block.input as Record<string, unknown> : {}
                if (block.name === QUESTION_TOOL || block.name === PLAN_TOOL) continue
                if (TASK_TOOLS.has(block.name)) {
                  applyTaskTool(thread, live, block.id, block.name, input)
                  continue
                }
                thread.items.push({
                  _tag: "Tool",
                  id: block.id,
                  name: block.name,
                  summary: toolSummary(block.name, input, thread.cwd),
                  input: clip(JSON.stringify(input, null, 2)),
                  output: null,
                  status: "running",
                  at: Date.now()
                })
                const kind = WRITE_TOOLS[block.name]
                const file = stringField(input, "file_path", "notebook_path")
                if (kind !== undefined && file !== null && !path.resolve(thread.cwd, file).startsWith(PLANS_FOLDER)) {
                  live.writes.set(block.id, { path: file, kind })
                }
              }
            }
            if (message.error !== undefined) {
              notice(
                thread,
                "error",
                message.error === "authentication_failed"
                  ? "Claude is not signed in. Run `claude` in a terminal and use /login, then try again."
                  : `Claude reported an error: ${message.error.replaceAll("_", " ")}.`
              )
              if (message.error === "authentication_failed") {
                setAccount({ ...account, state: "signedOut" })
              }
            }
            break
          }
          case "user": {
            if (message.parent_tool_use_id !== null) return
            const content = message.message.content
            if (!Array.isArray(content)) return
            for (const block of content) {
              if (block.type !== "tool_result") continue
              const created = live.creates.get(block.tool_use_id)
              if (created !== undefined) {
                live.creates.delete(block.tool_use_id)
                if (block.is_error !== true) {
                  const output = message.tool_use_result
                  const task = Predicate.isObject(output) && "task" in output ? output.task : undefined
                  const id = Predicate.isObject(task) && "id" in task
                    ? String(task.id)
                    : /#(\d+)/.exec(resultText(block.content))?.[1] ?? String(thread.todos.length + 1)
                  const tasks = turnTasks(thread, true)!
                  tasks.todos = [...tasks.todos, { id, ...created, status: "pending" }]
                  mirrorTasks(thread)
                }
                continue
              }
              const item = thread.items.findLast((item) => item.id === block.tool_use_id)
              if (item?._tag !== "Tool") continue
              item.status = block.is_error === true ? "error" : "ok"
              item.output = clip(resultText(block.content))
              const write = live.writes.get(block.tool_use_id)
              live.writes.delete(block.tool_use_id)
              if (write && item.status === "ok") recordArtifact(thread, write.path, write.kind)
            }
            break
          }
          case "result": {
            finishStreaming(thread, live)
            thread.stats.turns += 1
            // A session counts what it spent itself; the thread's total adds what came before.
            thread.stats.costUsd = live.costBase + message.total_cost_usd
            thread.stats.durationMs += message.duration_ms
            const queued = (message.queued_turn_count ?? 0) + session.input.pending
            const atLimit = live.overBudget || message.subtype === "error_max_budget_usd"
            if (atLimit && (thread.budgetUsd === null || thread.stats.costUsd < thread.budgetUsd)) {
              // The limit it stopped at was raised or lifted while it worked.
              live.carryOn = !live.stopping || live.overBudget
            } else if (atLimit) {
              notice(thread, "error", limitReached(thread))
            } else if (message.subtype !== "success" && !live.stopping) {
              const reason = message.errors.join(" ").trim()
              notice(thread, "error", reason === "" ? `The turn ended early (${message.subtype}).` : reason)
            } else if (live.stopping) {
              notice(thread, "info", "Stopped.")
            }
            live.overBudget = false
            if (queued > 0 && !live.stopping && !atLimit) {
              thread.status = "running"
            } else {
              thread.status = live.carryOn
                ? "running"
                : atLimit
                ? "error"
                : message.subtype === "success" || live.stopping
                ? "done"
                : "error"
              live.stopping = false
              // Nothing more to say: let the Claude Code process exit. The next
              // message resumes the session by id.
              session.input.end()
            }
            break
          }
          default:
            return
        }
        touch(thread)
      }

      // ---------------------------------------------------------------------
      // Permissions
      // ---------------------------------------------------------------------

      const settlePending = (thread: MutableThread, live: Live) => {
        if (
          live.pending.size === 0 && live.questions.size === 0 && live.plans.size === 0 && thread.status === "waiting"
        ) thread.status = "running"
      }

      /** Ends every wait a thread is in: requests are declined, questions go unanswered. */
      const releaseWaiting = (live: Live) => {
        for (const decide of [...live.pending.values()]) decide("deny")
        for (const answer of [...live.questions.values()]) answer(null)
        for (const answer of [...live.plans.values()]) answer(undefined)
      }

      /**
       * The agent presenting its plan. A thread asked to plan first has changed
       * nothing so far and waits here, in any permission mode, until the user
       * says to go ahead or asks for something different. Going ahead puts it
       * in the mode it would have had without the planning.
       */
      const presentPlan = (
        thread: MutableThread,
        live: Live,
        plan: string,
        options: { signal: AbortSignal; toolUseID: string }
      ): Promise<string | null | undefined> =>
        new Promise((resolve) => {
          const id = `plan-${options.toolUseID}`
          thread.items.push({ _tag: "Plan", id, plan: clip(plan, 20_000), status: "pending", changes: "", at: Date.now() })
          thread.status = "waiting"
          const answer = (changes: string | null | undefined) => {
            if (!live.plans.delete(id)) return
            const item = thread.items.findLast((item) => item.id === id)
            if (item?._tag === "Plan") {
              item.status = changes === undefined ? "dropped" : changes === null ? "approved" : "changed"
              item.changes = changes ?? ""
            }
            if (changes === null && thread.permissionMode === "plan") thread.permissionMode = live.afterPlan
            settlePending(thread, live)
            touch(thread)
            resolve(changes)
          }
          live.plans.set(id, answer)
          options.signal.addEventListener("abort", () => answer(undefined), { once: true })
          touch(thread)
        })

      const askPlan = async (
        thread: MutableThread,
        live: Live,
        input: Record<string, unknown>,
        options: { signal: AbortSignal; toolUseID: string }
      ): Promise<PermissionResult> => {
        const plan = stringField(input, "plan")
        if (plan === null) return { behavior: "deny", message: "The plan could not be read. Present it again with its text." }
        const changes = await presentPlan(thread, live, plan, options)
        return changes === null
          ? {
            behavior: "allow",
            updatedInput: input,
            updatedPermissions: [{ type: "setMode", mode: sdkMode(thread.permissionMode), destination: "session" }]
          }
          : changes === undefined
          ? { behavior: "deny", message: "The user did not answer. Stop here and do not start on the work." }
          : { behavior: "deny", message: `${DECLINED}${changes}\nRevise the plan to match and present it again.` }
      }

      /**
       * The agent asking the user something. The question goes into the
       * transcript and the thread waits, in any permission mode: bypass says
       * yes to actions, and a question is not one. The answers go back to the
       * agent as the result of its own tool call.
       */
      const askQuestion = (
        thread: MutableThread,
        live: Live,
        input: Record<string, unknown>,
        options: { signal: AbortSignal; toolUseID: string }
      ): Promise<PermissionResult> =>
        new Promise((resolve) => {
          const questions = questionsOf(input)
          if (questions.length === 0) {
            resolve({ behavior: "deny", message: "That question could not be read. Ask again with a question and its options." })
            return
          }
          const id = `question-${options.toolUseID}`
          thread.items.push({ _tag: "Question", id, questions, answers: [], status: "pending", at: Date.now() })
          thread.status = "waiting"
          const answer = (answers: ReadonlyArray<string> | null) => {
            if (!live.questions.delete(id)) return
            const item = thread.items.findLast((item) => item.id === id)
            if (item?._tag === "Question") {
              item.status = answers === null ? "unanswered" : "answered"
              item.answers = answers === null ? [] : questions.map((_, index) => answers[index] ?? "")
            }
            settlePending(thread, live)
            touch(thread)
            resolve(
              answers === null
                ? { behavior: "deny", message: "The user did not answer. Do not guess on their behalf: stop and say what you need decided." }
                : {
                  behavior: "allow",
                  updatedInput: {
                    ...input,
                    answers: Object.fromEntries(questions.map((question, index) => [question.question, answers[index] ?? ""]))
                  }
                }
            )
          }
          live.questions.set(id, answer)
          options.signal.addEventListener("abort", () => answer(null), { once: true })
          touch(thread)
        })

      const askPermission = (thread: MutableThread, live: Live) =>
      (
        toolName: string,
        input: Record<string, unknown>,
        options: { signal: AbortSignal; suggestions?: Array<PermissionUpdate>; toolUseID: string }
      ): Promise<PermissionResult> =>
        toolName === QUESTION_TOOL
          ? askQuestion(thread, live, input, options)
          : toolName === PLAN_TOOL
          ? askPlan(thread, live, input, options)
          : new Promise((resolve) => {
          // With permissions bypassed the answer is always yes, and the tool
          // call itself is the record of what ran.
          if (thread.permissionMode === "bypassPermissions") {
            resolve({ behavior: "allow", updatedInput: input })
            return
          }
          const id = `permission-${options.toolUseID}`
          const suggestions = options.suggestions ?? []
          thread.items.push({
            _tag: "Permission",
            id,
            toolName,
            summary: toolSummary(toolName, input, thread.cwd),
            input: clip(JSON.stringify(input, null, 2)),
            status: "pending",
            canAlwaysAllow: suggestions.length > 0,
            at: Date.now()
          })
          thread.status = "waiting"
          const decide = (decision: Decision) => {
            if (!live.pending.delete(id)) return
            const item = thread.items.findLast((item) => item.id === id)
            if (item?._tag === "Permission") item.status = decision === "deny" ? "denied" : "allowed"
            settlePending(thread, live)
            touch(thread)
            resolve(
              decision === "deny"
                ? { behavior: "deny", message: "The user declined this action." }
                : {
                  behavior: "allow",
                  updatedInput: input,
                  ...(decision === "always" ? { updatedPermissions: suggestions } : {})
                }
            )
          }
          live.pending.set(id, decide)
          options.signal.addEventListener("abort", () => decide("deny"), { once: true })
          touch(thread)
        })

      // ---------------------------------------------------------------------
      // Running a session
      // ---------------------------------------------------------------------

      const run = Effect.fnUntraced(function*(thread: MutableThread, live: Live, session: Session) {
        const consume = session.provider === "codex"
          ? Effect.tryPromise({ try: session.run, catch: (error) => error })
          : Stream.fromAsyncIterable(session.query, (error) => error).pipe(
            Stream.runForEach((message) => Effect.sync(() => handle(thread, live, session, message)))
          )
        yield* consume.pipe(
          Effect.catch((error) =>
            Effect.sync(() => {
              if (live.stopping || live.interrupted === session) return
              // A newer session has the thread now; this one's end is not its failure.
              if (live.session !== null && live.session !== session) return
              notice(thread, "error", error instanceof Error ? error.message : String(error))
              thread.status = "error"
            })
          ),
          Effect.ensuring(Effect.gen(function*() {
            // A follow-up can start the next session while this one is still
            // on its way out. What is running and waiting then belongs to the
            // new one, and is not this session's to clear.
            if (session.provider === "codex") session.query.close()
            const replaced = live.session !== null && live.session !== session
            if (live.session === session) live.session = null
            if (live.interrupted === session) live.interrupted = null
            if (replaced) return
            releaseWaiting(live)
            finishStreaming(thread, live)
            live.helpers.clear()
            for (const item of thread.items) {
              if (item._tag === "Tool" && item.status === "running") item.status = "error"
            }
            if (live.stopping && session.provider === "codex") notice(thread, "info", "Stopped.")
            const carryOn = live.carryOn && threads.has(thread.id)
            live.carryOn = false
            live.stopping = false
            if (carryOn) {
              // It stopped at a limit that no longer holds: it picks up where it was.
              thread.status = "running"
              touch(thread)
              yield* start(thread, "Carry on from where you stopped.", null, null)
              return
            }
            if (thread.status === "running" || thread.status === "waiting") thread.status = "done"
            if (threads.has(thread.id)) touch(thread)
          }))
        )
      })

      /**
       * Keeps a thread's cost current while a session runs, and keeps the
       * thread to its spending limit when it has one. The agent reports what a
       * turn cost only when the turn ends, so the running total is asked for
       * every few seconds, and the thread is stopped once it reaches the
       * limit. The limit given to the session itself is the backstop; this is
       * what makes a limit set or lowered mid-turn hold.
       */
      const watchSpending = Effect.fnUntraced(function*(thread: MutableThread, live: Live, session: AgentSession) {
        while (live.session === session) {
          yield* Effect.sleep("6 seconds")
          if (live.session !== session || live.stopping || thread.status !== "running") continue
          const usage = yield* Effect.tryPromise(() =>
            session.query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET({ skipBehaviors: true })
          ).pipe(Effect.timeout("5 seconds"), Effect.option)
          if (Option.isNone(usage) || live.session !== session || live.stopping) continue
          const spent = live.costBase + usage.value.session.total_cost_usd
          if (spent > thread.stats.costUsd) {
            thread.stats.costUsd = spent
            touch(thread)
          }
          if (thread.budgetUsd !== null && spent >= thread.budgetUsd) {
            live.overBudget = true
            yield* interrupt(thread, live, session)
          }
        }
      })

      /** Stops the turn a session is on. Whatever it was waiting for is let go of first. */
      const interrupt = Effect.fnUntraced(function*(thread: MutableThread, live: Live, session: Session) {
        live.stopping = true
        releaseWaiting(live)
        live.interrupted = session
        yield* Effect.tryPromise(async () => { await session.query.interrupt() }).pipe(
          Effect.timeout("3 seconds"),
          // An agent that does not answer the interrupt is closed outright.
          Effect.catch(() => Effect.sync(() => session.query.close()))
        )
        touch(thread)
      })

      /**
       * Starts a session for a thread and gives it its first message. `itemId`
       * is that message's id in the transcript, which is also the point its
       * file changes can be undone to; `null` for a message nobody sees.
       */
      const start: (
        thread: MutableThread,
        text: string,
        shot: Shot | null,
        itemId: string | null
      ) => Effect.Effect<void> = Effect.fnUntraced(function*(thread, text, shot, itemId) {
        const live = liveOf(thread.id)
        const { preferSubscription } = yield* settings.get
        const notes = yield* memory.list
        const common = {
          cwd: thread.cwd,
          resume: thread.sessionId,
          briefing: [standingInstructions(notes.map((note) => note.text)), worktreeBriefing(thread.worktree)]
            .filter((part) => part !== "").join("\n\n")
        }
        const session = thread.provider === "codex"
          ? openCodex({
            ...common,
            model: () => thread.model,
            effort: () => thread.effort,
            mode: () => thread.permissionMode,
            ask: askPermission(thread, live),
            plan: (plan, signal) => presentPlan(thread, live, plan, { signal, toolUseID: randomUUID() }),
            emit: (event) => {
              if (live.session === session) handleCodex(thread, live, event)
            }
          })
          : openSession({
            ...common,
            model: thread.model,
            permissionMode: thread.permissionMode,
            preferSubscription,
            canUseTool: askPermission(thread, live),
            budgetUsd: thread.budgetUsd === null ? null : Math.max(0.01, thread.budgetUsd - thread.stats.costUsd)
          })
        live.session = session
        live.stopping = false
        live.overBudget = false
        live.costBase = thread.stats.costUsd
        session.input.push(text, shot, itemId)
        yield* Effect.forkIn(run(thread, live, session), scope)
        if (session.provider === "claude") yield* Effect.forkIn(watchSpending(thread, live, session), scope)
      })

      /** Puts a message in a thread's transcript and hands it to the agent. */
      const post = Effect.fnUntraced(function*(thread: MutableThread, text: string, source: InputSource, shot: Shot | null) {
        const live = liveOf(thread.id)
        if (thread.budgetUsd !== null && thread.stats.costUsd >= thread.budgetUsd) {
          return yield* new ThreadError({
            message: `It has reached its spending limit of ${money(thread.budgetUsd)}, having spent about ` +
              `${money(thread.stats.costUsd)}. Raise the limit before sending it more work.`
          })
        }
        const itemId = randomUUID()
        thread.items.push({
          _tag: "User",
          id: itemId,
          text,
          source,
          ...(shot === null ? {} : { screenshot: true }),
          at: Date.now()
        })
        thread.status = "running"
        touch(thread)
        // The agent still remembers work that has since been undone, so it is told.
        const told = (live.undoNote === null ? "" : `${live.undoNote}\n\n`) + text + (shot === null ? "" : SCREEN_NOTE)
        live.undoNote = null
        // A session that has finished its turn has closed its input and is on
        // its way out. A message pushed to it would never be read, so the
        // follow-up starts the next session instead.
        if (live.session && !live.stopping && !live.session.input.closed) {
          live.session.input.push(told, shot, itemId)
        } else {
          yield* start(thread, told, shot, itemId)
        }
      })

      /**
       * Puts a thread into planning: it reads and thinks, changes nothing, and
       * presents a plan to be approved. The mode it was in is where it goes
       * back to once the plan is approved.
       */
      const planFirst = Effect.fnUntraced(function*(thread: MutableThread) {
        if (thread.permissionMode === "plan") return
        const live = liveOf(thread.id)
        live.afterPlan = thread.permissionMode === "default" ? "acceptEdits" : thread.permissionMode
        thread.permissionMode = "plan"
        const session = live.session
        if (session?.provider === "claude" && !session.input.closed) {
          yield* Effect.tryPromise(() => session.query.setPermissionMode("plan")).pipe(Effect.ignore)
        }
      })

      const send = Effect.fn("Threads.send")(function*(
        id: string,
        text: string,
        source: InputSource,
        screenshot = false,
        plan = false
      ) {
        const thread = threads.get(id)
        if (!thread || text.trim() === "") return
        if (thread.provider === "codex" && thread.status === "waiting") {
          return yield* new ThreadError({ message: "Answer the pending Codex request or stop the thread first." })
        }
        if (thread.provider === "codex" && plan && thread.status === "running") {
          return yield* new ThreadError({ message: "Stop this Codex turn before starting a read-only plan." })
        }
        // Taken first: a message that was to show the screen is not sent without it.
        const shot = screenshot ? yield* shoot : null
        if (plan) yield* planFirst(thread)
        yield* post(thread, text, source, shot)
      })

      // ---------------------------------------------------------------------
      // Who is signed in, asked once at startup without spending a turn
      // ---------------------------------------------------------------------

      yield* Effect.gen(function*() {
        const { defaultCwd, preferSubscription } = yield* settings.get
        const probe = openSession({
          cwd: defaultCwd,
          model: null,
          permissionMode: "plan",
          resume: null,
          preferSubscription,
          canUseTool: () => Promise.resolve({ behavior: "deny", message: "Not available." }),
          briefing: "",
          budgetUsd: null
        })
        const info = yield* Effect.tryPromise(() => probe.query.accountInfo()).pipe(
          Effect.timeout("20 seconds"),
          Effect.ensuring(Effect.sync(() => probe.query.close()))
        )
        const usesKey = info.apiKeySource !== undefined && info.apiKeySource !== "none" &&
          info.subscriptionType === undefined
        setAccount({
          state: info.email === undefined && !usesKey ? "signedOut" : usesKey ? "apiKey" : "subscription",
          detail: [info.subscriptionType, info.email ?? info.apiKeySource].filter(Boolean).join(" · "),
          claudeVersion: account.claudeVersion
        })
      }).pipe(
        Effect.catchCause((cause) => Effect.logWarning("Could not read the Claude account", cause)),
        Effect.forkScoped
      )
      const setModel = (id: string, model: string, source: InputSource) =>
        Effect.gen(function*() {
          const thread = threads.get(id)
          if (!thread || thread.model === model) return
          thread.model = model
          const name = model.replace(/\[.*\]$/, "")
          notice(thread, "info", `Model changed to ${name}${source === "voice" ? " by voice" : ""}.`)
          touch(thread)
          // A turn in flight switches at its next request; otherwise the next message starts on it.
          const session = lives.get(id)?.session
          if (session?.provider === "claude") yield* Effect.tryPromise(() => session.query.setModel(model)).pipe(Effect.ignore)
        })

      return Threads.of({
        list: Effect.sync(summaries),
        get: (id) =>
          Effect.sync(() => {
            const thread = threads.get(id)
            return thread ? snapshot(thread) : null
          }),
        create: Effect.fn("Threads.create")(function*(input) {
          const defaults = yield* settings.get
          const provider = input.provider ?? defaults.defaultProvider
          if (provider === "codex" && input.budgetUsd !== undefined && input.budgetUsd > 0) {
            return yield* new ThreadError({ message: "Codex cannot enforce a dollar limit. No thread was started." })
          }
          const isFolder = (folder: string) =>
            Effect.promise(() => fs.stat(folder).then((stat) => stat.isDirectory(), () => false))
          let cwd = input.cwd === null ? defaults.defaultCwd : resolveFolder(input.cwd, defaults.defaultCwd)
          if (!(yield* isFolder(cwd))) {
            // Not a path: it may be a project's name, as someone would say it.
            const said = input.cwd ?? ""
            const project = said === "" ? null : yield* projects.resolve(said)
            if (project === null) {
              const near = said === "" ? [] : yield* projects.find(said)
              return yield* new ThreadError({
                message: near.length === 0
                  ? `There is no folder at ${cwd}, and no project with a name like "${said}".`
                  : `There is no folder called "${said}". The closest projects are ${
                    near.slice(0, 4).map((match) => `${match.project.name} (${match.project.path})`).join(", ")
                  }. Ask the user which one they mean, then pass its path as folder.`
              })
            }
            cwd = project.path
          }
          const shot = input.screenshot === true ? yield* shoot : null
          const id = randomUUID()
          const title = titleOf(input.prompt, input.title)
          // Two threads changing the same files would undo each other's work.
          // A thread gets its own copy of the repository when another is
          // already working in the folder itself, or when one was asked for.
          const repo = yield* Effect.promise(() => repoRoot(cwd))
          let worktree: Worktree | null = null
          let sharedWith: string | null = null
          if (repo !== null) {
            for (const other of threads.values()) {
              if (other.worktree !== null || (other.status !== "running" && other.status !== "waiting")) continue
              if ((yield* Effect.promise(() => repoRoot(other.cwd))) === repo) sharedWith = other.title
            }
            if (input.separate === true || sharedWith !== null) {
              const made = yield* Effect.promise(() =>
                createWorktree({ cwd, title, threadId: id, root: path.join(app.getPath("userData"), "worktrees") })
              )
              if (made !== null) {
                worktree = made.worktree
                cwd = made.cwd
              }
            }
          }
          const now = Date.now()
          const thread: MutableThread = {
            id,
            title,
            cwd,
            worktree,
            status: "idle",
            provider,
            model: input.model ?? (provider === "codex"
              ? null
              : input.intelligence ? intelligenceModels[input.intelligence] : defaults.defaultModel),
            effort: provider === "codex" && input.intelligence ? effortFor(input.intelligence) : null,
            permissionMode: input.permissionMode ?? defaults.defaultPermissionMode,
            sessionId: null,
            createdAt: now,
            updatedAt: now,
            stats: { turns: 0, costUsd: 0, durationMs: 0 },
            budgetUsd: input.budgetUsd !== undefined && input.budgetUsd > 0 ? input.budgetUsd : null,
            artifacts: [],
            todos: [],
            items: []
          }
          threads.set(thread.id, thread)
          if (input.planFirst === true) yield* planFirst(thread)
          if (worktree !== null && repo !== null) {
            notice(
              thread,
              "info",
              `Working in its own copy of ${path.basename(repo)}, on the branch ${worktree.branch}` +
                (sharedWith === null ? "" : `, because “${oneLine(sharedWith, 60)}” is already working there`) +
                ". Changes in the original folder that were not committed are not in the copy."
            )
          }
          yield* post(thread, input.prompt, input.source, shot)
          return summarize(thread)
        }),
        send,
        stop: (id) =>
          Effect.gen(function*() {
            const thread = threads.get(id)
            const live = lives.get(id)
            if (!thread || !live?.session) return
            yield* interrupt(thread, live, live.session)
          }),
        remove: (id) =>
          Effect.gen(function*() {
            const live = lives.get(id)
            if (live) {
              live.stopping = true
              live.interrupted = live.session
              live.session?.query.close()
            }
            // A copy nothing was done in goes with its thread; one with work in it stays on disk.
            const copy = threads.get(id)?.worktree ?? null
            if (copy !== null) yield* Effect.promise(() => removeUntouchedWorktree(copy).catch(() => false))
            threads.delete(id)
            lives.delete(id)
            dirty.delete(id)
            unsaved.delete(id)
            yield* store.remove(id)
            events.publish({ _tag: "ThreadDeleted", id })
            summariesDirty = true
          }),
        setMode: (id, mode, source) =>
          Effect.gen(function*() {
            const thread = threads.get(id)
            if (!thread) return
            const live = lives.get(id)
            // Changing approvals must never release the read-only planning turn.
            if (thread.provider === "codex" && thread.permissionMode === "plan" && live?.session && mode !== "plan") {
              live.afterPlan = mode
              notice(thread, "info", "This permission change will take effect after plan approval.")
              touch(thread)
              return
            }
            if (thread.permissionMode === mode) return
            const wasBypassed = thread.permissionMode === "bypassPermissions"
            thread.permissionMode = mode
            const how = source === "voice" ? " by voice" : ""
            if (mode === "bypassPermissions") {
              notice(thread, "info", `Permissions bypassed${how}. The agent now approves commands and edits here automatically.`)
            } else if (wasBypassed) {
              notice(thread, "info", `Permissions are back on${how}.`)
            } else if (source === "voice") {
              notice(thread, "info", "Permission mode changed by voice.")
            }
            // Whatever is already waiting is covered by the same decision.
            if (mode === "bypassPermissions" && live) {
              for (const decide of [...live.pending.values()]) decide("allow")
            }
            touch(thread)
            const session = live?.session
            if (session?.provider === "claude") {
              yield* Effect.tryPromise(() => session.query.setPermissionMode(sdkMode(mode))).pipe(Effect.ignore)
            }
          }),
        resolvePermission: (id, requestId, decision, source) =>
          Effect.sync(() => {
            const thread = threads.get(id)
            const decide = lives.get(id)?.pending.get(requestId)
            if (!thread || !decide) return
            // A spoken decision leaves a line in the transcript, so it can be traced later.
            if (source === "voice") {
              const item = thread.items.findLast((item) => item.id === requestId)
              const what = item?._tag === "Permission" ? `${item.toolName} ${item.summary}`.trim() : "a request"
              notice(thread, "info", `${decision === "deny" ? "Declined" : "Approved"} by voice: ${oneLine(what, 80)}`)
            }
            decide(decision)
          }),
        answerQuestion: (id, questionId, answers) =>
          Effect.sync(() => {
            lives.get(id)?.questions.get(questionId)?.(answers)
          }),
        answerPlan: (id, planId, changes, source) =>
          Effect.sync(() => {
            const thread = threads.get(id)
            const answer = lives.get(id)?.plans.get(planId)
            if (!thread || !answer) return
            const said = changes === null ? null : changes.trim()
            const how = source === "voice" ? " by voice" : ""
            const live = lives.get(id)
            notice(
              thread,
              "info",
              said !== null && said !== ""
                ? `Changes to the plan asked for${how}: ${oneLine(said, 160)}`
                : `Plan approved${how}.` +
                  (thread.permissionMode === "plan" && live?.afterPlan === "acceptEdits"
                    ? " Its file edits now go through without asking; commands still ask."
                    : "")
            )
            answer(said === "" ? null : said)
          }),
        setBudget: (id, budgetUsd, source) =>
          Effect.gen(function*() {
            const thread = threads.get(id)
            if (!thread) return
            if (thread.provider === "codex") return yield* new ThreadError({ message: "Codex cannot enforce a dollar limit." })
            const next = budgetUsd !== null && budgetUsd > 0 ? budgetUsd : null
            if (next === thread.budgetUsd) return
            thread.budgetUsd = next
            const how = source === "voice" ? " by voice" : ""
            notice(thread, "info", next === null ? `Spending limit removed${how}.` : `Spending limit set to ${money(next)}${how}.`)
            touch(thread)
          }),
        undo: (id, dryRun, source) =>
          Effect.gen(function*() {
            const thread = threads.get(id)
            if (!thread) return null
            const target = thread.items.findLast((item): item is Extract<MutableItem, { _tag: "User" }> =>
              item._tag === "User" && item.undone !== true
            )
            const answer = (possible: boolean, reason: string, rest?: Partial<ThreadUndo>): ThreadUndo => ({
              possible,
              reason,
              done: false,
              request: oneLine(target?.text ?? "", 120),
              files: [],
              added: 0,
              deleted: 0,
              ...rest
            })
            if (thread.provider === "codex") return answer(false, "File undo is unavailable for Codex threads.")
            if (target === undefined) return answer(false, "There is nothing left to undo in this thread.")
            if (thread.status === "running" || thread.status === "waiting") {
              return answer(false, "It is still working. Stop it first, then undo.")
            }
            if (thread.sessionId === null) return answer(false, "It has not done anything yet.")
            const live = liveOf(id)
            // Files are put back by the agent's own program, which has the backups.
            // Between turns none is running, so one is opened on the same session.
            const running = live.session?.provider === "claude" && !live.session.input.closed ? live.session : null
            const { preferSubscription } = yield* settings.get
            const session = running ?? openSession({
              cwd: thread.cwd,
              model: thread.model,
              permissionMode: "plan",
              resume: thread.sessionId,
              preferSubscription,
              canUseTool: () => Promise.resolve({ behavior: "deny", message: "Not available." }),
              briefing: "",
              budgetUsd: null
            })
            const rewind = (dry: boolean) =>
              Effect.tryPromise(() => session.query.rewindFiles(target.id, { dryRun: dry })).pipe(
                Effect.timeout("30 seconds"),
                Effect.option
              )
            return yield* Effect.gen(function*() {
              const would = yield* rewind(true)
              if (Option.isNone(would)) return answer(false, "The thread's saved files could not be reached.")
              if (!would.value.canRewind) {
                return answer(
                  false,
                  "This request cannot be undone: " +
                    (would.value.error ?? "no copy of the files was kept for it, as for work done before undo existed") + "."
                )
              }
              // The agent's own notes for a plan go back too, but they are not the thread's work.
              const files = (would.value.filesChanged ?? [])
                .filter((file) => !path.resolve(thread.cwd, file).startsWith(PLANS_FOLDER))
                .map((file) => path.relative(thread.cwd, file) || file)
              const what = { files, added: would.value.insertions ?? 0, deleted: would.value.deletions ?? 0 }
              if (files.length === 0) {
                return answer(false, "That request changed no files with the agent's editing tools, so there is nothing to put back.")
              }
              if (dryRun) return answer(true, "", what)
              const did = yield* rewind(false)
              if (Option.isNone(did) || !did.value.canRewind) {
                return answer(false, "The files could not be put back" + (Option.isSome(did) && did.value.error ? `: ${did.value.error}` : "") + ".")
              }
              target.undone = true
              notice(
                thread,
                "info",
                `Undone${source === "voice" ? " by voice" : ""}: ${files.length} ${files.length === 1 ? "file" : "files"} put back ` +
                  `as ${files.length === 1 ? "it was" : "they were"} before “${oneLine(target.text, 60)}”.`
              )
              // Each undo is told: two in a row put back two requests' worth.
              live.undoNote = (live.undoNote === null ? "" : `${live.undoNote}\n`) + `[At the user's request, the file changes you made for the request “${oneLine(target.text, 160)}” ` +
                "were undone: those files are back as they were before it. Anything commands you ran created or changed " +
                "was not undone. Do not redo that work unless asked.]"
              touch(thread)
              return answer(true, "", { ...what, done: true })
            }).pipe(Effect.ensuring(Effect.sync(() => {
              if (running === null) session.query.close()
            })))
          }),
        artifact: (threadId, artifactId) =>
          Effect.sync(() => {
            const artifact = threads.get(threadId)?.artifacts.find((artifact) => artifact.id === artifactId)
            return artifact ? { ...artifact } : null
          }),
        cwd: (threadId) => Effect.sync(() => threads.get(threadId)?.cwd ?? null),
        changes: (id) =>
          Effect.promise(async () => {
            const thread = threads.get(id)
            return thread === undefined ? null : await changesIn(thread.cwd, thread.worktree)
          }),
        setModel,
        setIntelligence: (id, level, source) => {
          const thread = threads.get(id)
          if (thread?.provider !== "codex") return setModel(id, intelligenceModels[level], source)
          return Effect.sync(() => {
            thread.effort = effortFor(level)
            notice(thread, "info", `Codex will use ${thread.effort} reasoning effort from the next turn.`)
            touch(thread)
          })
        },
        account: Effect.sync(() => account)
      })
    })
  )
}
