import { spawn, type ChildProcessWithoutNullStreams } from "node:child_process"
import { randomUUID } from "node:crypto"
import { readdirSync } from "node:fs"
import { homedir } from "node:os"
import * as path from "node:path"
import { createInterface } from "node:readline"
import type { CodexEffort, PermissionMode, Todo } from "../../shared/domain.ts"
import type { Shot } from "./screen.ts"

type Fields = Record<string, unknown>
const fields = (value: unknown): Fields =>
  value !== null && typeof value === "object" ? value as Fields : {}
const list = (value: unknown): Fields[] => Array.isArray(value) ? value.map(fields) : []
const string = (value: unknown) => typeof value === "string" ? value : ""

export type CodexEvent =
  | { type: "session"; id: string; model: string }
  | { type: "text"; id: string; text: string; delta: boolean }
  | { type: "tasks"; todos: Todo[] }
  | { type: "tool"; id: string; name: string; input: Fields; output: string | null; status: "running" | "ok" | "error" }
  | { type: "file"; path: string; kind: "created" | "edited" }
  | { type: "turn"; durationMs: number }

interface Options {
  cwd: string
  resume: string | null
  briefing: string
  // The host can change these while a plan is waiting for approval.
  mode(): PermissionMode
  model(): string | null
  effort(): CodexEffort | null
  ask(name: string, input: Fields, options: { signal: AbortSignal; toolUseID: string }): Promise<{
    behavior: string
    updatedInput?: Fields
  }>
  plan(text: string, signal: AbortSignal): Promise<string | null | undefined>
  emit(event: CodexEvent): void
}

// Finder launches apps without the login shell's PATH. Include Homebrew and
// versioned npm installs, whose codex launcher also needs the matching node.
function codexEnv() {
  const env = { ...process.env }
  delete env.ELECTRON_RUN_AS_NODE
  delete env.OPENAI_API_KEY
  delete env.ANTHROPIC_API_KEY
  delete env.ANTHROPIC_AUTH_TOKEN
  const dirs = (env.PATH ?? "").split(path.delimiter).filter(path.isAbsolute)
  dirs.push(path.join(homedir(), ".local/bin"), "/opt/homebrew/bin", "/usr/local/bin")
  const nvm = path.join(homedir(), ".nvm/versions/node")
  try {
    for (const version of readdirSync(nvm).sort((a, b) => b.localeCompare(a, "en", { numeric: true }))) {
      dirs.push(path.join(nvm, version, "bin"))
    }
  } catch {
    // nvm is optional.
  }
  env.PATH = dirs.join(path.delimiter)
  return env
}

const briefing = `The person directs this thread by voice. Use update_plan to show progress on multi-step work.
When you need a decision, use request_user_input if available. Ask one short question with brief options.
When asked for a plan first, only inspect the project. Give the proposed plan as the final reply and stop.`

const inputFor = (text: string, shot: Shot | null) => [
  ...(shot ? [{ type: "image", url: `data:${shot.mediaType};base64,${shot.data}` }] : []),
  { type: "text", text, text_elements: [] }
]

/** One private stdio app-server per active thread. A later turn resumes it by id. */
export function openCodex(options: Options) {
  let child: ChildProcessWithoutNullStreams | undefined
  let threadId = ""
  let turnId = ""
  let closed = false
  let waitingForPlan = false
  let stopping = false
  let planning = false
  let planText = ""
  let started = 0
  let serial = 0
  let failure: Error | undefined
  const abort = new AbortController()
  const requests = new Map<string | number, AbortController>()
  const edits = new Map<string, Fields[]>()
  const queued: ReturnType<typeof inputFor>[] = []
  const steering = new Map<number, ReturnType<typeof inputFor>>()
  const send = (payload: unknown) => {
    if (!closed && child?.stdin.writable) child.stdin.write(JSON.stringify(payload) + "\n")
  }
  const close = () => {
    if (closed) return
    closed = true
    abort.abort()
    for (const request of requests.values()) request.abort()
    requests.clear()
    child?.stdin.end()
    child?.kill()
  }
  const interrupt = async () => {
    stopping = true
    if (!turnId) return close()
    send({ id: "stop", method: "turn/interrupt", params: { threadId, turnId } })
    setTimeout(close, 2500).unref()
  }
  const steer = () => {
    while (turnId && queued.length && !stopping) {
      const input = queued.shift()!
      steering.set(++serial, input)
      send({ id: serial, method: "turn/steer", params: { threadId, expectedTurnId: turnId, input } })
    }
  }
  const input = {
    get closed() { return closed },
    push(text: string, shot: Shot | null = null) {
      if (closed || stopping) return
      queued.push(inputFor(text, shot))
      steer()
    }
  }

  const startTurn = () => {
    planning = options.mode() === "plan"
    planText = ""
    started = Date.now()
    const input = queued.shift()!
    if (planning) {
      input.push({ type: "text", text: "Plan only. Make no changes. End with the proposed plan for approval.", text_elements: [] })
    }
    // Keep approval routing in the host, including bypass, so "ask me again"
    // takes effect even in the middle of a turn. Planning cannot escalate.
    send({ id: "turn", method: "turn/start", params: {
      threadId, input, model: options.model(), effort: options.effort(),
      approvalPolicy: planning ? "never" : "untrusted", approvalsReviewer: "user",
      sandboxPolicy: options.mode() === "acceptEdits"
        ? { type: "workspaceWrite", writableRoots: [], networkAccess: false, excludeTmpdirEnvVar: true, excludeSlashTmp: true }
        : { type: "readOnly", networkAccess: false }
    } })
  }

  // A turn and the acknowledgement of a last-second steer may arrive in
  // either order. Wait for both before proposing a plan or closing the input.
  const advance = async () => {
    if (stopping || closed) return false
    if (turnId || steering.size) return true
    if (planning && !queued.length) {
      if (!planText.trim()) throw new Error("Codex finished without returning a plan.")
      waitingForPlan = true
      const changes = await options.plan(planText, abort.signal)
      waitingForPlan = false
      if (failure) throw failure
      if (changes === undefined || stopping || closed) return false
      queued.push(inputFor(changes ?? "The user approved the plan. Implement it now.", null))
    }
    if (!queued.length) return false
    startTurn()
    return true
  }

  const answer = async (method: string, params: Fields, signal: AbortSignal) => {
    const context = { signal, toolUseID: randomUUID() }
    if (method === "item/tool/requestUserInput") {
      const questions = list(params.questions)
      if (stopping || !questions.length || questions.some((q) => q.isSecret || !string(q.id) || !string(q.question))) {
        return { answers: {} }
      }
      const result = await options.ask("AskUserQuestion", { questions }, context)
      const answers = fields(result.updatedInput?.answers)
      return { answers: result.behavior === "allow" ? Object.fromEntries(questions.map((q) =>
        [string(q.id), { answers: [string(answers[string(q.question)])] }]
      )) : {} }
    }
    const allow = async (name: string, input: Fields) =>
      !planning && !stopping && (await options.ask(name, input, context)).behavior === "allow"
    if (method === "item/permissions/requestApproval") {
      const description = params.permissions ? JSON.stringify(params.permissions) : ""
      const approved = description && await allow("Permissions", { description, reason: params.reason })
      return { permissions: approved ? params.permissions : {}, scope: "turn" }
    }
    if (method === "item/commandExecution/requestApproval") {
      const command = string(params.command) || string(params.reason)
      const approved = command && await allow("Bash", { command, cwd: params.cwd, reason: params.reason, network: params.networkApprovalContext })
      return { decision: approved ? "accept" : "decline" }
    }
    if (method === "item/fileChange/requestApproval") {
      const changes = edits.get(string(params.itemId)) ?? []
      const description = changes.map((change) => string(change.path)).join(", ") || string(params.grantRoot) || string(params.reason)
      const approved = description && await allow("Apply patch", { description, changes, reason: params.reason, grantRoot: params.grantRoot })
      return { decision: approved ? "accept" : "decline" }
    }
    if (method === "mcpServer/elicitation/request") return { action: "decline" }
    return undefined
  }

  const itemEvent = (item: Fields, done: boolean) => {
    const id = string(item.id)
    if (!id) return
    if (item.type === "agentMessage" || item.type === "plan") {
      if (done) {
        if (planning) planText = string(item.text)
        else options.emit({ type: "text", id, text: string(item.text), delta: false })
      }
      return
    }
    const status = !done ? "running" : item.status === "completed" ? "ok" : "error"
    const tool = (name: string, input: Fields, output: string | null) =>
      options.emit({ type: "tool", id, name, input, output, status })
    if (item.type === "commandExecution") {
      tool("Bash", { command: item.command, cwd: item.cwd }, string(item.aggregatedOutput))
    } else if (item.type === "fileChange") {
      const changes = list(item.changes)
      if (done) edits.delete(id)
      else edits.set(id, changes)
      tool("Apply patch", { description: changes.map((change) => change.path).join(", "), changes }, null)
      if (status === "ok") for (const change of changes) {
        const kind = fields(change.kind)
        const file = string(kind.move_path) || string(change.path)
        if (file && kind.type !== "delete") options.emit({ type: "file", path: file, kind: kind.type === "add" ? "created" : "edited" })
      }
    } else if (item.type === "mcpToolCall") {
      tool(`${item.server} · ${item.tool}`, fields(item.arguments), done ? JSON.stringify(item.error ?? item.result ?? null) : null)
    }
  }

  async function run() {
    if (closed) return
    const proc = spawn("codex", ["app-server"], { cwd: options.cwd, env: codexEnv() })
    child = proc
    const lines = createInterface({ input: proc.stdout })
    const fail = (error: Error) => {
      if (closed) return
      failure = error
      close()
      lines.close()
    }
    proc.on("error", (error) => fail(new Error(`Could not launch Codex. Install the Codex CLI and run codex login. ${error.message}`)))
    proc.once("close", () => {
      if (waitingForPlan) fail(new Error("Codex closed while waiting for the plan. Send a message to resume."))
    })
    proc.stdin.on("error", fail)
    proc.stderr.resume()
    const startup = setTimeout(() => fail(new Error("Codex did not start in time. Check the CLI and run codex login.")), 30000)
    try {
      send({ id: "init", method: "initialize", params: { clientInfo: { name: "future_of_ai_interface", version: "1.0" } } })
      for await (const line of lines) {
        if (closed) break
        const { method, id, result, error, params } = fields(JSON.parse(line))
        const data = fields(result)
        const p = fields(params)
        if (typeof method === "string" && (typeof id === "number" || typeof id === "string")) {
          const controller = new AbortController()
          requests.set(id, controller)
          // Continue reading while the user decides. Codex can cancel a pending request.
          void answer(method, p, controller.signal).then((result) => {
            if (!requests.delete(id) || closed) return
            send(result === undefined ? { id, error: { code: -32601, message: "Unsupported Codex request" } } : { id, result })
          }).catch(fail)
          continue
        }
        if (typeof id === "number" && steering.has(id)) {
          const input = steering.get(id)!
          steering.delete(id)
          // Completion and a last-second follow-up can cross on the wire.
          if (error) queued.push(input)
          if (!await advance()) return
          continue
        }
        if (error) throw new Error(string(fields(error).message) || "Codex rejected the request.")
        if (id === "init") {
          send({ method: "initialized", params: {} })
          send({ id: "account", method: "account/read", params: {} })
        } else if (id === "account") {
          if (!data.account && data.requiresOpenaiAuth) throw new Error("Run codex login in Terminal, then try again.")
          send({ id: "thread", method: options.resume ? "thread/resume" : "thread/start", params: {
            ...(options.resume ? { threadId: options.resume } : {}),
            cwd: options.cwd, model: options.model(), sandbox: "read-only", approvalPolicy: "untrusted",
            // The CLI otherwise exposes the tool but rejects questions in default mode.
            config: { "features.default_mode_request_user_input": true },
            approvalsReviewer: "user", developerInstructions: [briefing, options.briefing].filter(Boolean).join("\n\n")
          } })
        } else if (id === "thread") {
          threadId = string(fields(data.thread).id)
          if (!threadId) throw new Error("Codex returned no thread id.")
          options.emit({ type: "session", id: threadId, model: string(data.model) })
          startTurn()
        } else if (id === "turn") {
          clearTimeout(startup)
          turnId = string(fields(data.turn).id)
          if (!turnId) throw new Error("Codex returned no turn id.")
          steer()
        } else if (!threadId || p.threadId !== threadId) {
          continue
        } else if (method === "serverRequest/resolved") {
          const key = p.requestId
          if (typeof key === "string" || typeof key === "number") {
            requests.get(key)?.abort()
            requests.delete(key)
          }
        } else if (method === "item/agentMessage/delta" && !planning) {
          options.emit({ type: "text", id: string(p.itemId), text: string(p.delta), delta: true })
        } else if (method === "item/started" || method === "item/completed") {
          itemEvent(fields(p.item), method === "item/completed")
        } else if (method === "turn/plan/updated") {
          options.emit({ type: "tasks", todos: list(p.plan).map((step, index) => ({
            id: String(index + 1), content: string(step.step), activeForm: string(step.step),
            status: step.status === "inProgress" ? "in_progress" : step.status === "completed" ? "completed" : "pending"
          })) })
        } else if (method === "turn/completed") {
          const turn = fields(p.turn)
          if (turn.id !== turnId) continue
          turnId = ""
          options.emit({ type: "turn", durationMs: Date.now() - started })
          if (stopping) return
          if (turn.status !== "completed") throw new Error(string(fields(turn.error).message) || "Codex stopped before finishing.")
          if (!await advance()) return
        }
      }
      if (failure) throw failure
      if (!closed) throw new Error("Codex exited unexpectedly. Check the Codex CLI and your login.")
    } finally {
      clearTimeout(startup)
      close()
    }
  }
  return { provider: "codex" as const, input, query: { close, interrupt }, run }
}

export type CodexSession = ReturnType<typeof openCodex>
