# Contributing

Thanks for wanting to help. This page covers running the app from source, how the code is laid out,
and how changes and releases are made. For what the app does, see the [README](README.md).

Bugs and ideas go in [issues](https://github.com/darasus/future-of-ai-interface/issues). For anything
larger than a fix, open an issue first so the approach can be agreed before you build it.

## Run it from source

You need a Mac with Apple silicon, Node 24, pnpm 12.23.0 (the version `pnpm-lock.yaml` was written
with), stable Rust with Cargo on PATH for GPUI builds, and a signed-in coding agent.
Use `codex login` for the local Codex CLI or `claude` followed by `/login` for Claude Code.

```bash
pnpm install
```

```bash
node node_modules/electron/install.js
```

```bash
pnpm dev
```

The second command downloads the Electron binary, which pnpm does not do on install.

For voice, put an OpenAI key in `.env.local` beside `package.json`. The file is ignored by git, and a
copy run from source reads it at startup:

```
OPENAI_API_KEY=sk-…
```

A copy run from source keeps its threads in `~/Library/Application Support/future-of-ai-interface-dev`,
apart from an installed copy's, so the two never write over each other. The first time it starts it
copies the installed app's threads, if there are any.

| Command | What it does |
| --- | --- |
| `pnpm native` | Build and run the [GPUI interface](native/README.md) with its own data folder |
| `pnpm dev` | Runs the app from source. Changes to the window reload it; changes to the main process need a restart |
| `pnpm typecheck` | Type-checks everything |
| `pnpm build` | Builds the production bundles into `out/`; `pnpm start` runs them |
| `pnpm build:mac` | Builds the installable app into `release/` |
| `scripts/release-notes.sh HEAD` | Prints what the next release's notes would say |

## How the code is laid out

| Path | What it holds |
| --- | --- |
| `native/src` | Rust and GPUI window, thread viewer and service connection |
| `src/shared` | Schemas for threads, settings and the rest, and the typed list of requests the window can make of the main process |
| `src/main` | The Electron main process. One Effect service per concern, in `services/` |
| `src/preload` | The sandboxed bridge exposed to the page as `window.fai` |
| `src/renderer` | The window, written with `@effect/ui`: one component per panel, stream queries for live data |

The main process's services:

| Service | What it is for |
| --- | --- |
| `Threads` | Runs agents through the Claude Agent SDK or Codex app server and turns what they report into each thread's transcript |
| `Voice` | Starts a voice session with OpenAI, and holds the assistant's instructions and the list of tools it can call |
| `Projects` | Finds the project folders on the machine and matches a spoken name to one |
| `Memory` | What the assistant was asked to remember, and how the last conversation ended |
| `Attention` | Notifications and the Dock badge |
| `Shortcut` | The key combination that starts voice from any app |
| `Updates` | Checking for, downloading and installing new versions |
| `Artifacts` | Reading the files a thread wrote, for the files view |
| `Events` | Everything the main process tells the window goes through here |
| `Database`, `ThreadStore`, `SettingsStore` | The SQLite database and what is kept in it |
| `screen.ts`, `worktrees.ts`, `agent.ts`, `codex.ts` | Plain functions: taking a picture of the screen, git working copies, and starting an agent session |

Everything is stored in one SQLite file, opened with Node's built-in `node:sqlite` through
`@effect/sql-sqlite-node`, so there is no native module to compile. Tables are created and changed by
the migrations in `src/main/services/Database.ts`; add a new numbered one, never edit one that has
shipped in a way that changes what it does to an existing database.

`@effect/ui` is not on npm yet and is installed from the Effect team's snapshot builds, so its API may
change. `node_modules/@effect/ui/AGENTS.md` is the reference to read before changing the window.

## Things to keep true

- **Voice is the only way to direct a thread.** No text boxes and no buttons for starting, steering,
  approving or stopping one. The window is for reading. Settings is the exception.
- **Nothing is decided for the user.** The assistant never approves, answers a thread's question,
  deletes, or loosens permissions unless the user has just said so. The code enforces this where it
  can, as well as the instructions: see how `VoiceClient` only passes on an approval for a request the
  user has heard.
- **The assistant says little.** Its instructions in `Voice.ts` set a length for each kind of reply.
  If you give it something new to say, say how short.
- **You can talk the moment you ask to.** The microphone opens first and
  `src/renderer/src/voice/held-microphone.js` keeps what it hears until the conversation has connected,
  then plays it in faster than life until it has caught up. That file runs on the audio thread and is
  shipped as it is, so it is plain JavaScript and imports nothing.
- **Nothing is appended to a conversation as it starts.** The person may already be talking, and an
  append at that moment cuts off their first words. What a conversation should know from its first
  word goes into the instructions it is created with: `briefing` in `Voice.ts`.
- **A Claude thread's cost is a running total.** A session only reports what it spent itself, and a thread is
  many sessions, so `Threads` adds each to what came before and asks for the total every few seconds
  while one runs. That is also what holds a thread to its spending limit.
- **Comments say why.** A comment explains what the code cannot: the reason, the constraint, the thing
  that would otherwise be undone by the next person.

### Adding something the assistant can do

A voice tool lives in three places, and the compiler does not connect them for you:

1. `src/main/services/Voice.ts`: the tool's definition in `voiceTools`, and a line in
   `backendInstructions` saying when to use it.
2. `src/renderer/src/voice/VoiceClient.ts`: a `case` in `runTool` that does the work and returns a
   short result for the assistant to speak from.
3. `src/renderer/src/components/VoiceOrb.ts`: the label shown while the tool runs, in `toolLabels`.

A new request from the window to the main process goes in `src/shared/ipc.ts` and
`src/main/handlers.ts`. A missing or extra handler does not compile.

## Trying a change

CI type-checks and builds every pull request. After `pnpm build`, run `node --test scripts/test-codex.mjs`
on macOS with the Codex CLI installed. It exercises the worker and CLI with a local model fixture,
temporary Codex home and temporary board data. For manual checks:

- `FAI_DATA_DIR=/some/empty/folder pnpm dev` runs a copy with its own data, leaving your threads alone.
  Such a copy does not take the global shortcut, so it cannot answer when you meant to talk to the real app.
- `pnpm exec electron-vite dev --remoteDebuggingPort 9222` lets you drive and inspect the window over
  the Chrome DevTools Protocol; adding `--inspect 9230` does the same for the main process.
- `FAI_SCREEN_FIXTURE=/path/to/image.png` uses that image in place of the real screen, so "look at my
  screen" can be tried without granting screen recording.
- `FAI_UPDATE_FEED=<url>` points the updater at a feed of your own.

A voice session uses your OpenAI key and live threads use the selected agent’s account, so tests that start them
cost real usage. Use the smallest model ("this one is simple") and short tasks.

In the pull request, say how you tried the change and what you did not try.

## Commits and pull requests

- Branch from `main` and open a pull request against it. CI has to pass.
- **A commit's first line is a line in the release notes.** Write it as what changed for someone using
  the app, in plain words: "Quit on the first request", not "fix before-quit race". Use the body for
  why the change was needed and anything a reviewer should know.
- Keep a pull request to one thing. Two unrelated changes are two pull requests.
- If you change what the app does, change the README with it.

## Releasing

For maintainers.

1. Bump `version` in `package.json` and `native/Cargo.toml`, refresh `native/Cargo.lock`, and commit it as `Release X.Y.Z`.
2. Tag the commit `vX.Y.Z` and push the tag.

The release workflow (`.github/workflows/release.yml`) builds the macOS app for Apple silicon, signs
and notarizes it, and publishes it to GitHub Releases, which is where installed copies look for
updates. Its notes list every commit since the release before, and an installed copy shows the same
notes when it offers the update.

Signing needs the repository secrets `MAC_CSC_LINK`, `MAC_CSC_KEY_PASSWORD`, `APPLE_ID`,
`APPLE_APP_SPECIFIC_PASSWORD` and `APPLE_TEAM_ID`. Without them the build is signed ad hoc: it runs,
and finds new versions, but cannot install them, because macOS only lets a properly signed app be
replaced in place.

Do not change `appId` in `electron-builder.yml`. An installed copy can only update to a build with
the same identifier.

## License

The project is MIT licensed, and contributions are accepted under the same licence. See
[LICENSE](LICENSE).
