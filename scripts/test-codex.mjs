// Run after pnpm build on macOS. Exercise the real Electron worker and Codex
// CLI with temporary stores and a loopback Responses fixture, without a model key.
import assert from "node:assert/strict"
import { spawn } from "node:child_process"
import { once } from "node:events"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { createServer } from "node:http"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { createInterface } from "node:readline"
import test from "node:test"
import { setTimeout as sleep } from "node:timers/promises"

async function worker(env) {
  const proc = spawn("node_modules/electron/dist/Electron.app/Contents/MacOS/Electron", [".", "--gpui-engine"], {
    env, stdio: ["pipe", "pipe", "inherit"]
  })
  const lines = createInterface({ input: proc.stdout })[Symbol.asyncIterator]()
  async function receive(tag) {
    for (;;) {
      const { value, done } = await lines.next()
      assert(!done, "Worker closed unexpectedly")
      if (!value.startsWith("fai:")) continue
      const message = JSON.parse(value.slice(4))
      if (message._tag === tag) return message
    }
  }
  await receive("Ready")
  return {
    async call(name, payload) {
      proc.stdin.write("fai:" + JSON.stringify({ name, payload }) + "\n")
      const reply = await receive("Reply")
      assert.equal(reply.name, name)
      if (!reply.ok) throw new Error(reply.error)
      return reply.value
    },
    async stop() {
      if (proc.exitCode !== null || proc.signalCode !== null) return
      const closed = once(proc, "close")
      proc.stdin.end()
      await closed
    }
  }
}

test("Codex approvals, plans, resume and stop through the board", { timeout: 60000 }, async (t) => {
  const root = mkdtempSync(join(tmpdir(), "fai-codex-"))
  const cwd = join(root, "project")
  const data = join(root, "board")
  const home = join(root, "codex")
  for (const dir of [cwd, data, home, join(data, "threads")]) mkdirSync(dir)
  writeFileSync(join(data, "threads", "old.json"), JSON.stringify({
    id: "old", title: "Existing thread", cwd, status: "done", model: "sonnet", permissionMode: "default",
    sessionId: "old-session", createdAt: 1, updatedAt: 1, stats: { turns: 1, costUsd: 1, durationMs: 1 },
    items: [], artifacts: []
  }))

  const requests = []
  const responses = []
  const server = createServer(async (req, res) => {
    if (!req.url.endsWith("/responses")) return res.writeHead(404).end()
    let body = ""
    for await (const chunk of req) body += chunk
    requests.push(JSON.parse(body))
    const item = await responses.shift()
    if (!item) return res.writeHead(400).end()
    const id = "response_" + requests.length
    res.writeHead(200, { "Content-Type": "text/event-stream" })
    const send = (type, data) => res.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`)
    send("response.created", { response: { id } })
    send("response.output_item.done", { item })
    send("response.completed", { response: { id, status: "completed", output: [item] } })
    res.end()
  })
  server.listen(0, "127.0.0.1")
  await once(server, "listening")
  writeFileSync(join(home, "config.toml"), `model_provider="fixture"
model="gpt-5.4"
[model_providers.fixture]
name="Fixture"
base_url="http://127.0.0.1:${server.address().port}/v1"
wire_api="responses"
`)
  const env = {
    ...process.env, FAI_DATA_DIR: data, CODEX_HOME: home, OPENAI_API_KEY: "", CODEX_API_KEY: ""
  }
  let app = await worker(env)
  t.after(async () => {
    await app.stop()
    server.close()
    rmSync(root, { recursive: true, force: true })
  })
  const patch = (file) => ({
    type: "custom_tool_call", name: "apply_patch", call_id: "patch_" + file,
    input: `*** Begin Patch\n*** Add File: ${file}\n+hello\n*** End Patch\n`
  })
  const reply = (text) => ({
    type: "message", role: "assistant", id: "msg_" + text, content: [{ type: "output_text", text }]
  })
  assert.equal((await app.call("threads.get", { id: "old" })).provider, "claude")
  assert.equal((await app.call("settings.get")).defaultProvider, "claude")
  await app.call("settings.update", { defaultProvider: "codex", defaultModel: "sonnet" })
  const input = { prompt: "Add hello", cwd, source: "voice", intelligence: "low", model: null, permissionMode: null }
  await assert.rejects(app.call("threads.create", { ...input, budgetUsd: 1 }), /dollar limit/)
  responses.push(patch("hello"), reply("done"))
  const { id, provider } = await app.call("threads.create", input)
  assert.equal(provider, "codex")
  const waitFor = async (status) => {
    for (let i = 0; i < 200; i++) {
      const thread = await app.call("threads.get", { id })
      if (thread.status === status) return thread
      assert.notEqual(thread.status, "error", JSON.stringify(thread.items))
      await sleep(50)
    }
    assert.fail("Timed out waiting for " + status)
  }
  const pending = (thread, tag) => thread.items.find((item) => item._tag === tag && item.status === "pending").id
  const requestId = pending(await waitFor("waiting"), "Permission")
  assert(!existsSync(join(cwd, "hello")))
  await app.call("threads.resolvePermission", { id, requestId, decision: "allow", source: "voice" })
  const first = await waitFor("done")
  assert.equal(readFileSync(join(cwd, "hello"), "utf8"), "hello\n")
  assert.equal(first.artifacts[0].relPath, "hello")
  assert.equal(first.model, "gpt-5.4")
  assert.equal(requests[0].reasoning.effort, "low")
  assert.equal(first.items.at(-1).text, "done")
  assert.equal((await app.call("threads.undo", { id, dryRun: true })).possible, false)
  await app.stop()
  app = await worker(env)
  assert.equal((await app.call("settings.get")).defaultProvider, "codex")
  await app.call("settings.update", { defaultProvider: "claude" })
  await app.call("threads.setIntelligence", { id, level: "best", source: "voice" })
  responses.push(patch("too-early"), reply("proposal"), reply("implemented"))
  await app.call("threads.send", { id, text: "Plan an update", planFirst: true, source: "voice" })
  const planId = pending(await waitFor("waiting"), "Plan")
  assert(!existsSync(join(cwd, "too-early")))
  assert.equal(requests.at(-1).reasoning.effort, "xhigh")
  await app.call("threads.answerPlan", { id, planId, changes: null, source: "voice" })
  const next = await waitFor("done")
  assert.equal(next.sessionId, first.sessionId)
  assert.equal(next.items.at(-1).text, "implemented")
  assert.equal(next.stats.turns, 3)
  await app.call("threads.setMode", { id, mode: "default" })
  responses.push({
    type: "function_call", name: "request_user_input", call_id: "ask",
    arguments: JSON.stringify({ questions: [{
      id: "color", header: "Color", question: "Which color?",
      options: [{ label: "Blue", description: "Cool" }, { label: "Red", description: "Warm" }]
    }] })
  }, reply("answered"))
  await app.call("threads.send", { id, text: "Ask a question", source: "voice" })
  const questionId = pending(await waitFor("waiting"), "Question")
  await app.call("threads.answerQuestion", { id, questionId, answers: ["Purple"] })
  await waitFor("done")
  const answer = requests.at(-1).input.find((item) => item.type === "function_call_output" && item.call_id === "ask")
  assert.deepEqual(JSON.parse(answer.output).answers.color.answers, ["Purple"])

  // Hold a model request open until the user steers the running turn.
  const gate = Promise.withResolvers()
  const before = requests.length
  responses.push(gate.promise, reply("steered"))
  await app.call("threads.send", { id, text: "Start another task", source: "voice" })
  for (let i = 0; requests.length === before && i < 200; i++) await sleep(50)
  assert(requests.length > before)
  await app.call("threads.send", { id, text: "Include the README", source: "voice" })
  gate.resolve({
    type: "function_call", name: "update_plan", call_id: "tasks",
    arguments: JSON.stringify({ plan: [{ step: "Read the docs", status: "in_progress" }] })
  })
  const steered = await waitFor("done")
  assert.equal(steered.todos[0].content, "Read the docs")
  assert.match(JSON.stringify(requests.at(-1).input), /Include the README/)

  responses.push({
    type: "function_call", name: "exec_command", call_id: "cmd",
    arguments: JSON.stringify({ cmd: "touch declined" })
  }, reply("declined"))
  await app.call("threads.send", { id, text: "Run a command", source: "voice" })
  const command = pending(await waitFor("waiting"), "Permission")
  await app.call("threads.resolvePermission", { id, requestId: command, decision: "deny", source: "voice" })
  await waitFor("done")
  assert(!existsSync(join(cwd, "declined")))

  responses.push(patch("blocked"))
  await app.call("threads.send", { id, text: "Another file", source: "voice" })
  await waitFor("waiting")
  await app.call("threads.stop", { id })
  const stopped = await waitFor("done")
  assert(stopped.items.some((item) => item._tag === "Permission" && item.status === "denied"))
  assert(!existsSync(join(cwd, "blocked")))
})
