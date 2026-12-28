# Rust and GPUI window

![The GPUI voice display and thread list with simulated speech and example threads](preview.png)

Run `pnpm native` from the repository root on Apple silicon. The launcher builds the
service worker and runs the optimized GPUI app. The first run compiles Rust dependencies.
Use the same Node, pnpm and Xcode setup as the Electron app, plus stable Rust. Run
`pnpm install --frozen-lockfile` once in a new checkout.

GPUI draws the whole window, including the audio-reactive pixel ribbon, talk button, scrolling
caption, thread list, transcript, file viewer, voice guide and settings. Click the center of the
ribbon or press Space to toggle voice. Use ⌘, for Settings, ? for the guide and Esc to go back.

The development copy stores its data in
`~/Library/Application Support/future-of-ai-interface-native`. It starts with an empty
board. It reads the same development environment files as the Electron app. You can also
set the OpenAI key in Settings. A custom `FAI_DATA_DIR` must point to a dedicated folder.
Keep it separate from installed and development copies to avoid concurrent database writes.

## Reading threads

Replies, plans and Markdown files use the same GitHub-style Markdown renderer.
Expand a turn to inspect its steps, then click a tool to see its input and output.
Choose a file to preview it, switch between **Source** and **Preview**, or use
**Show in Finder**. The thread and file keep separate scroll positions.

- Drag to select text, including across paragraphs and tables. Double-click a word,
  triple-click a block, or use ⌘A to select the expanded content. Copy with ⌘C.
- Click inline code to copy it. Use **Copy** on a code block to keep its indentation.
- Hover over a link to see its destination. Web links open in your browser and
  references to recorded thread files open in the preview.
- Esc clears the selection, leaves the file preview, then returns to the board.
  Use your voice to direct a thread, answer questions and approve changes.

## Packaging

The installed app launches the GPUI window from its Helpers folder. The hidden
Electron host keeps the original bundle ID, SQLite store, keychain, agent SDK,
approval logic, WebRTC microphone worklet, global shortcut and automatic updates.
The processes use private inherited pipes. Closing the window hides the app and
stops voice. Use ⌘Q to quit.

For development, `pnpm native` starts GPUI first and runs the service host from
the checkout. That copy disables the global shortcut and automatic updates.
Use `pnpm build:unpack` to build a standalone app on Apple silicon.

HTML previews use native text and layout without CSS, scripts or external
resources. Embedded images appear as links with alt text. Recorded images open
in the file viewer. Use `pnpm dev` for the Electron UI.

## Checks

From the repository root with Cargo on PATH, run the following commands. The worker
test uses a new temporary database and closes it without starting a voice session.

```sh
pnpm typecheck
pnpm build
cargo test --manifest-path native/Cargo.toml --locked -- --include-ignored
cargo clippy --manifest-path native/Cargo.toml --locked --all-features --all-targets -- -D warnings
```

The optional snapshot mode draws fixtures offscreen with GPUI and exits.
Use `FAI_COMPACT=1` to check the minimum window size.
Set `FAI_VIEW` to `board`, `hover`, `listening`, `speaking`, `settings`, `guide`, `thread`, `plan`,
`steps`, `rich`, `file`, `reader` or `controls`. Leave it unset for the empty board.
The controls fixture exercises click targets and keyboard navigation. The reader
fixture checks selection, copying, file navigation and link activation. Snapshot
mode starts no helper and intercepts clipboard writes and external links.

```sh
FAI_SNAPSHOT=/tmp/gpui.png FAI_VIEW=speaking cargo run --locked --features snapshots --manifest-path native/Cargo.toml
```
