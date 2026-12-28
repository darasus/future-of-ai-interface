# Future of AI Interface

A desktop app for running Claude and Codex coding agents by voice. Each piece of work is a **thread**: one agent
working in a folder on your Mac. You start, steer, approve and stop threads by talking; the screen is
for reading what they are doing and what they made.

<p align="center">
  <a href="https://github.com/darasus/future-of-ai-interface/releases/latest"><img src="https://img.shields.io/github/v/release/darasus/future-of-ai-interface?label=latest&amp;color=2e86ff" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/macOS-Apple%20silicon-555" alt="macOS on Apple silicon">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/darasus/future-of-ai-interface?color=555" alt="MIT license"></a>
</p>

<p align="center">
  <a href="https://github.com/darasus/future-of-ai-interface/releases/latest"><img src="https://img.shields.io/badge/Download%20for%20Mac-2e86ff?style=for-the-badge&amp;logo=apple&amp;logoColor=white" height="40" alt="Download for Mac"></a>
</p>

![The board with a pixelated voice ribbon, a thread waiting for approval, an active thread and three finished threads](native/preview.png)

There are no text boxes and no buttons for directing a thread. Press Space, say what you want, and a
voice assistant turns it into work for an agent, then tells you when the agent finishes or needs you.

## What it does

- **Runs agents side by side.** Start as many threads as you like. The board shows what each is doing in
  a line; a thread that needs you comes to the top.
- **Reads you what matters.** When a thread wants to run a command or has a question, the assistant says
  so and passes on your answer. Nothing is approved unless you say it.
- **Shows the work.** Read Markdown replies, expand tool inputs and outputs, and preview files.
  Click a link to open it. Drag to select text and press ⌘C to copy, or click inline code to copy it.
- **Knows your projects.** "In the billing project" is enough; it finds the folder.
- **Sees your screen when asked.** "Look at this error" sends a picture of the screen with the task.
- **Keeps threads out of each other's way.** A second thread in the same repository gets its own copy
  on its own branch.
- **Remembers.** Tell it once that you always use pnpm, and every thread from then on is told too.
- **Works from the background.** A shortcut starts a conversation from any app, and a notification
  tells you when a thread finishes or is waiting.

| A thread waiting for approval | A Markdown reply with clickable links and code |
| --- | --- |
| ![A request to run a command, answered by saying allow it or decline it](docs/thread.png) | ![A thread with a table, code sample and checklist](docs/files.png) |

## Install

You need:

- A Mac with Apple silicon.
- At least one coding agent signed in on this Mac.
  - For [Codex](https://developers.openai.com/codex/cli/), install the Codex CLI and run `codex login`
    in Terminal. The app uses your local CLI and its configured model.
  - For [Claude Code](https://code.claude.com/docs/en/overview), run `claude` in Terminal and use `/login`.
- An [OpenAI API key](https://platform.openai.com/api-keys) for the voice.

Then:

1. Download the `.dmg` from the [latest release](https://github.com/darasus/future-of-ai-interface/releases/latest)
   and drag the app to Applications.
2. Click **Set up voice**, paste your OpenAI key and click **Save key**. It is kept in your keychain.
3. Choose **Settings → Coding agents → Default agent**. Claude is the initial default.
4. Press Space and allow the microphone when macOS asks.

Say “Use Codex to review the last commit” or “Ask Claude to write tests” to choose an agent for one new
thread. Changing the default leaves existing threads with their original agent, even after a restart.

Codex uses a read-only sandbox by default and sends requests for edits and commands to the board.
It can run trusted commands such as listing files without asking. “Plan first” keeps the workspace
read-only until you approve a plan. After approval, Codex can edit files in the workspace.
Changes to Codex workspace write access take effect on the next turn. If you want to revoke write
access immediately or switch an active task to planning, stop the thread first. Dollar estimates, spending limits and file undo are
available only on Claude threads. A request to start Codex with a spending limit will stop before work begins.

The app keeps itself up to date and preserves your threads and settings.
To run a separate development copy of the [Rust and GPUI window](native/README.md), use `pnpm native`.

## Talking to it

Press **Space** or click **Start talking** to begin. Press Space again to end the conversation.
You can also click the center of the pixel ribbon. Control+Shift+Space works from any other app.

Your voice lifts the blue edge of the ribbon. The assistant’s voice extends the red edge.
The button shows **Listening** or **Speaking**, with a single line of conversation above it.
If you turn on Reduce Motion in macOS, the ribbon stays still and the button still shows who’s talking.

On the [voice screen](docs/voice.png), click the folder at the top left to change where new threads
start. The book icon opens the **Voice guide** and the sliders open **Settings**. Press **?** for
voice examples or **⌘,** for Settings.

You can talk straight away. The conversation takes a second or two to connect, and what you say in
that time is kept and played to the assistant once it is there, a little faster than you said it, so it
has caught up with you by the end of your sentence.

What you can say:

| Say | What happens |
| --- | --- |
| "Start a thread that…" (optionally "in the folder…") | A new thread starts in that folder, or your default one. The assistant gives it a title of a few words, which is how it is listed and referred to afterwards |
| "…in the billing project" | The folder is found from the project's name. The assistant knows the projects in your default folder and the usual places (`~/projects`, `~/code` and so on) and asks when two fit |
| "Look at this error on my screen and fix it" | A picture of the screen your pointer is on goes to the thread with the task. macOS asks once for permission to record the screen |
| "…on its own branch" / "…in a separate copy" | The thread works in a git worktree made for it, on a new `fai/…` branch. This also happens by itself when another thread is already working in the same repository |
| "…this one is simple" / "…this needs the best model" | Claude selects Haiku, Sonnet, Opus or Fable. Codex uses low, medium, high or extra-high reasoning effort on its configured model. Omit the level to use the agent’s default |
| "…plan it first" | The thread reads and thinks, changes nothing, and stops with a plan. The assistant tells you what it intends to do; say "go ahead", or say what to change and it plans again. Once you approve, its file edits go through without asking; commands still ask |
| "Tell that thread to…" | A follow-up is sent to an existing thread |
| "Allow it" / "Decline it" | Answers what a paused thread is asking for, once it has been read to you |
| (your answer to a question) | When a thread stops to ask you something, the assistant reads you the question and its options and passes on what you say: one of the options, or your own words |
| "Stop asking, bypass permissions" | That thread, or every thread in the conversation, runs without asking |
| "Ask me again" | Turns permission prompts back on |
| "Stop that thread" | Interrupts a thread that is working |
| "What's it doing?" | What the thread is on now, and what any helper agents it started are doing, in a line each |
| "What has it cost?" / "Stop it if it goes over two dollars" | What the thread has cost so far at API prices, which is an estimate on a subscription, and a cap on it. A thread that reaches its cap stops and takes no more work until you raise it |
| "Undo what that thread did" | Puts back the files its latest request changed, after telling you which and asking. Say it again to go one request further back. It covers files the agent edited itself, not what a command it ran created or changed |
| "What did it change?" | The files a thread changed and how many lines. For a thread with its own copy, everything since the copy was made |
| "Commit that" / "Open a pull request" / "Merge it" | Passed to the thread as a follow-up; its agent does it |
| "Remember that I always use pnpm" / "Forget that" | Kept between conversations, told to the assistant each time you start talking, and given to every thread as a standing instruction. Settings lists what is remembered |
| "Open the thread about…" / "Go back to the list" | Shows that thread in the window, or returns to the list |
| "Delete that thread" / "Delete the finished ones" | Removes threads for good. One idle thread goes at once; several, or one still working, are read back to you first and go only after you say yes. Files they wrote stay on disk |

The assistant speaks up on its own when a thread needs approval, has a question for you, finishes or
fails, and otherwise says as little as will do. A thread that has asked something waits until you
answer; the assistant cannot answer for you. Decisions made by voice leave a line in the thread's
transcript, and a thread running without permission prompts shows a red **Bypass** beside its name when
you open it.

The [thread list](docs/board.png) shows a status for ongoing work and the last update time for
finished threads. Hover over a title to see the agent, folder and latest activity.
Filter the list by status or use **Expand thread list** beside the filters to see more threads.
Click a thread to open it. The voice controls move to the bottom of the window and your conversation
continues. **Esc** clears a selection, leaves a file preview, then returns to the list.
Use **Source** to see the original Markdown or HTML. HTML previews use native text, without
page scripts, stylesheets or external resources. Choose **Show in Finder** to open the full file.

## When the window is not in front

**Talk from any app.** Control+Shift+Space starts and stops a conversation without bringing the window
forward. A rising tone says it is listening and a falling one that it stopped. Settings offers two other
combinations and Off, and says so if another app already has the one you picked.

**Notifications.** When a thread finishes, fails, has a question or needs approval, and neither a
conversation nor the window is there to tell you, macOS shows a notification; clicking it opens the
thread. The Dock icon counts the threads waiting on an approval or an answer.

**Picking up where you left off.** The last few turns of a conversation are kept, and the next one within
twelve hours is told how it ended.

## Working copies

A thread that gets its own copy of a repository works in `worktrees/` inside the app's data folder. Changes
in the original folder that were not committed are not in the copy, and the thread's work stays on its
branch until it is merged. Deleting a thread removes its copy and branch only if nothing was done there;
a copy with a commit or a changed file is left on disk.

## Accounts and what leaves your Mac

Threads, transcripts, settings and what the assistant remembers are kept in one database on this Mac,
in `~/Library/Application Support/future-of-ai-interface`. The app uses these services:

- **Claude threads talk to Anthropic.** They run through the [Claude Agent SDK](https://code.claude.com/docs/en/agent-sdk/overview),
  which starts the Claude Code program that ships inside the app. With **Use my Claude login** on (the
  default) they sign in the way the `claude` command does, with your subscription, and ignore
  `ANTHROPIC_API_KEY`. Turn it off to bill an API key from your environment instead.
- **Codex threads use the local [Codex app server](https://developers.openai.com/codex/app-server/).**
  The CLI sends requests to its configured model provider and keeps its own session history on this Mac.
  Deleting a thread from the board leaves that CLI history in place. The app keeps the voice API key
  separate from Codex.
- **The voice talks to OpenAI.** Speech goes straight between the app and OpenAI's Live API. Your key is
  encrypted with the macOS keychain and never reaches the page that draws the window. What you say while
  a conversation is still connecting is held in memory until it connects, and dropped if it does not.
- **A picture of your screen goes to the selected agent’s provider** only when you ask for it
  in that request.

Anthropic does not allow third-party products to offer claude.ai login to their users without approval.
Using your own login on your own Mac is what this app does; a version handed out to other people would
need API-key authentication.

## Updates

An installed copy keeps itself up to date. It looks for a new version a few seconds after it starts
and every four hours after that. A cyan dot beside **Settings** indicates an update.
Open **Settings** to check for updates, see release notes, download or restart.
You can also choose how the app handles new versions.

| Setting | What happens with a new version |
| --- | --- |
| Tell me | The app says there is one and waits for you to download it |
| Download it (the default) | It is downloaded in the background, and waits for you to restart |
| Install it | It is downloaded, and the app restarts into it once the window is out of sight and no thread is working |

A downloaded version also goes in when you quit the app in the ordinary way. By voice: "is there an
update?", "check for updates", "restart to update". A copy run from source with `pnpm dev` has nothing
to update and says so.

## Contributing

Bug reports and ideas are welcome as [issues](https://github.com/darasus/future-of-ai-interface/issues).
To work on the code, see [CONTRIBUTING.md](CONTRIBUTING.md): how to run it from source, how it is laid
out, and how changes and releases are made.

## License

MIT. See [LICENSE](LICENSE).

The skills under `.claude/skills` are from [emilkowalski/skills](https://github.com/emilkowalski/skills)
and are covered by their own MIT licence, which is in that folder. They guide Claude Code when it
works on this repository's animations; they are not part of the app.
