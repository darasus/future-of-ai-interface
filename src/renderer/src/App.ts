import { Command, Component, Mount, Subscription, UiSchema } from "@effect/ui"
import { Html, HtmlSubscription } from "@effect/ui/html"
import { Layer, Schema, Stream } from "effect"
import { AsyncResult } from "effect/reactivity"
import type { ThreadStatus, ThreadSummary, UpdateStatus } from "../../shared/domain.ts"
import { folderName, shortTime, statusLabel } from "./format.ts"
import { VoiceGuide } from "./components/VoiceGuide.ts"
import { Icon } from "./components/icons.ts"
import { appEvent, Bridge } from "./services/Bridge.ts"
import { MarkReady, RowMotion } from "./components/mounts.ts"
import { PickDefaultFolder, SettingsPanel } from "./components/SettingsPanel.ts"
import { ThreadPanel } from "./components/ThreadPanel.ts"
import { VoiceOrb } from "./components/VoiceOrb.ts"
import { RunUpdate } from "./components/updates.ts"
import { GetSettings, WatchAccount, WatchSummaries, WatchUpdate } from "./queries.ts"

const filters = ["All", "Active", "Done", "Failed"] as const
const Filter = Schema.Literals(filters)
const category: Record<ThreadStatus, typeof Filter.Type> = {
  idle: "Active", running: "Active", waiting: "Active", done: "Done", error: "Failed"
}

export const AppMessage = UiSchema.TaggedEnum({
  ToggledGuide: {},
  ToggledList: {},
  VoiceToggled: { setup: Schema.Boolean },
  OptionsChanged: { open: Schema.Boolean },
  Filtered: { filter: Filter },
  ClickedThread: { id: Schema.String },
  ClickedSettings: {},
  ClickedFolder: {},
  RequestedCloseSettings: {},
  RequestedCloseThread: {},
  DeletedThread: {},
  PressedEscape: {},
  ClickedDownloadUpdate: {},
  ClickedInstallUpdate: {},
  VoiceAskedToShow: { id: Schema.NullOr(Schema.String) }
})

type H = Html.H<typeof AppMessage.Type>

/** Threads that need the person come first, then the ones working, then the finished. */
const rank: Record<ThreadStatus, number> = { waiting: 0, error: 0, running: 1, idle: 1, done: 2 }

const ThreadRow = (h: H, thread: ThreadSummary) => {
  const state = thread.activity !== "" ? thread.activity : thread.preview
  return h.li.key(thread.id).children(
    h.button.class("row", `is-${thread.status}`)
      .attrs({ type: "button", title: [thread.title, thread.cwd, state].join("\n") })
      .on("click", AppMessage.ClickedThread({ id: thread.id }))
      .children(
        h.span.class("status-dot", `is-${thread.status}`),
        h.span.class("row-text").children(
          h.span.class("row-title").children(thread.title),
          h.span.class("row-state", thread.activity !== "" && "is-live").children(
            thread.provider === "codex" ? "Codex" : "Claude", state !== "" && ` · ${state}`
          )
        ),
        h.span.class("row-folder").children(Icon(h, "folder"), h.span(folderName(thread.worktree?.repo ?? thread.cwd))),
        h.span.class("row-status").children(statusLabel[thread.status]),
        h.span.class("row-time").children(shortTime(thread.updatedAt)),
        Icon(h, "chevron")
      )
  )
}

/** Keep update actions in the same place as the other secondary controls. */
const UpdatePill = (h: H, status: UpdateStatus) => {
  const state = status.state
  switch (state._tag) {
    case "Available":
      return h.button.class("update-pill").attrs({ type: "button", title: `Download version ${state.version}` })
        .on("click", AppMessage.ClickedDownloadUpdate()).children("Update available")
    case "Downloading":
      return h.span.class("update-pill is-busy").attr("role", "status").children(`Downloading update ${state.percent}%`)
    case "Ready":
      return h.button.class("update-pill is-ready")
        .attrs({ type: "button", title: `Restart into version ${state.version}` })
        .on("click", AppMessage.ClickedInstallUpdate()).children("Restart to update")
    case "Installing":
      return h.span.class("update-pill is-busy").attr("role", "status").children("Installing update")
    default:
      return false
  }
}

export const AppNoDeps = Html.component({
  name: "App",
  model: Schema.Struct({
    expanded: Schema.Boolean,
    guideOpen: Schema.Boolean,
    optionsOpen: Schema.Boolean,
    filter: Filter,
    selectedId: Schema.NullOr(Schema.String),
    settingsOpen: Schema.Boolean,
    /** On returning to the board, restore the previous row and keyboard focus. */
    returnId: Schema.NullOr(Schema.String)
  }),
  message: AppMessage,
  queries: {
    settings: { query: GetSettings, args: () => ({}) },
    summaries: { query: WatchSummaries, args: () => ({}) },
    account: { query: WatchAccount, args: () => ({}) },
    update: { query: WatchUpdate, args: () => ({}) }
  }
}).make({
  init: () => ({
    expanded: false, guideOpen: false, optionsOpen: false, filter: "All" as const,
    selectedId: null, settingsOpen: false, returnId: null
  }),
  update: {
    ToggledList: ($) => $.evolve({ expanded: !$.model.expanded }).viewTransition(["resize"]),
    VoiceToggled: ($, { setup }) => setup
      ? $.evolve({ optionsOpen: false, guideOpen: false, settingsOpen: true, returnId: null }).viewTransition(["switch"])
      : $.evolve({ optionsOpen: false, guideOpen: false }),
    ToggledGuide: ($) => $.evolve({ optionsOpen: false, guideOpen: !$.model.guideOpen }),
    OptionsChanged: ($, { open }) => $.evolve({ optionsOpen: open }),
    Filtered: ($, { filter }) => $.evolve({ filter, returnId: null }),
    ClickedThread: ($, { id }) =>
      $.evolve({ selectedId: id, settingsOpen: false, returnId: null }).viewTransition(["open"]),
    ClickedFolder: ($) => $.evolve({ optionsOpen: false }).run(PickDefaultFolder.make().pipe(Command.asNoop)),
    ClickedSettings: ($) =>
      $.evolve({ optionsOpen: false, settingsOpen: !$.model.settingsOpen, returnId: null }).viewTransition(["switch"]),
    RequestedCloseSettings: ($) => $.evolve({ settingsOpen: false }).viewTransition(["switch"]),
    RequestedCloseThread: ($) =>
      $.evolve({ selectedId: null, returnId: $.model.selectedId }).viewTransition(["close"]),
    DeletedThread: ($) => $.evolve({ selectedId: null, returnId: null }).viewTransition(["delete"]),
    VoiceAskedToShow: ($, { id }) => {
      if (!$.model.settingsOpen && id === $.model.selectedId) return $.model
      return $.evolve({
        selectedId: id,
        settingsOpen: false,
        returnId: id === null ? $.model.selectedId : null
      }).viewTransition(["switch"])
    },
    ClickedDownloadUpdate: ($) => $.evolve({ optionsOpen: false }).run(RunUpdate.make({ action: "download" })),
    ClickedInstallUpdate: ($) => $.evolve({ optionsOpen: false }).run(RunUpdate.make({ action: "install" })),
    // Escape goes back one step: out of settings, then out of the thread.
    PressedEscape: ($) =>
      $.model.settingsOpen
        ? $.evolve({ settingsOpen: false }).viewTransition(["switch"])
        : $.evolve({ selectedId: null, returnId: $.model.selectedId }).viewTransition(["close"])
  },
  subscriptions: ({ model }) => [
    // A notification that was clicked asks for its thread, the way the assistant would.
    Subscription.make(
      "reveal",
      appEvent("Reveal").pipe(Stream.map((event) => AppMessage.VoiceAskedToShow({ id: event.threadId })))
    ),
    !model.guideOpen && HtmlSubscription.onDocument("keydown", ({ key, meta, editable, repeat }) => {
      if (repeat) return
      if (key === "Escape" && !model.optionsOpen && (model.settingsOpen || model.selectedId !== null)) return AppMessage.PressedEscape()
      if (meta && key === ",") return AppMessage.ClickedSettings()
      if (key === "?" && !editable) return AppMessage.ToggledGuide()
    })
  ],
  view: (h, model) => {
    const loaded = AsyncResult.isSuccess(h.queries.summaries) ? h.queries.summaries.value : []
    const threads = [...loaded].sort((a, b) => rank[a.status] - rank[b.status] || b.updatedAt - a.updatedAt)
    const account = AsyncResult.isSuccess(h.queries.account) ? h.queries.account.value : null
    const update = AsyncResult.isSuccess(h.queries.update) ? h.queries.update.value : null
    // A thread that was deleted elsewhere leaves nothing to show.
    const selectedId = threads.some((thread) => thread.id === model.selectedId) ? model.selectedId : null
    const detail = model.settingsOpen || selectedId !== null
    const settings = AsyncResult.isSuccess(h.queries.settings) ? h.queries.settings.value : null
    const hasFailures = threads.some((thread) => thread.status === "error")
    const updateAction = update !== null && UpdatePill(h, update)
    const visible = threads.filter((thread) => model.filter === "All" || category[thread.status] === model.filter)
    const resizeLabel = model.expanded ? "Restore voice display" : "Expand thread list"
    const expanded = model.expanded && threads.length > 0
    return h.div.class(
      "shell", (detail || expanded) && "docked", !detail && expanded && "expanded", threads.length === 0 && "is-empty"
    ).onMount(MarkReady({ after: 900 })).children(
      h.button.class("icon-btn", "options-toggle", !!updateAction && "has-update")
        .attrs({ type: "button", title: "More options", "aria-label": "More options", popovertarget: "options" })
        .children(Icon(h, "more")),
      h.div.class("options").attrs({ id: "options", role: "group", "aria-label": "App options" })
        .popover("auto", model.optionsOpen)
        .on("toggle", ({ open }) => AppMessage.OptionsChanged({ open }))
        .children(
          settings !== null && !detail &&
            h.button.attrs({ type: "button", title: `Change default folder · ${settings.defaultCwd}` })
              .on("click", AppMessage.ClickedFolder()).children(
                Icon(h, "folder"), "Default folder", h.span.class("folder-name").children(folderName(settings.defaultCwd))
              ),
          h.button.attrs({ type: "button", "aria-haspopup": "dialog" })
            .on("click", AppMessage.ToggledGuide()).children(Icon(h, "guide"), "Voice guide", h.kbd("?")),
          h.button.attr("type", "button").on("click", AppMessage.ClickedSettings()).children(
            Icon(h, "settings"), model.settingsOpen ? "Close settings" : "Settings", h.kbd("⌘,")
          ),
          updateAction
        ),
      VoiceGuide(h, model.guideOpen, AppMessage.ToggledGuide()),
      // Keep the same conversation as the stage docks under a thread or settings.
      VoiceOrb(h, {
        // The conversation is told which thread is in front of the user.
        props: {
          openThreadId: model.settingsOpen ? null : selectedId,
          needsKey: settings?.hasOpenAiKey === false,
          settingsOpen: model.settingsOpen
        },
        onEmit: {
          Toggled: ({ setup }) => AppMessage.VoiceToggled({ setup }),
          RequestedShow: ({ threadId }) => AppMessage.VoiceAskedToShow({ id: threadId })
        }
      }),
      !detail && threads.length > 0 && h.main.class("board").children(
        h.div.class("threads").children(
          h.div.class("board-head").children(
            h.h2("Threads"),
            h.div.class("filters").attrs({ role: "group", "aria-label": "Filter threads" }).children(
              ...filters.map((filter) =>
                (filter !== "Failed" || hasFailures || model.filter === "Failed") &&
                h.button.key(filter).class("text-btn", filter === model.filter && "active")
                  .attrs({ type: "button", "aria-pressed": String(filter === model.filter) })
                  .on("click", AppMessage.Filtered({ filter })).children(filter)
              ),
              h.span.class("divider"),
              h.button.class("icon-btn").attrs({ type: "button", title: resizeLabel, "aria-label": resizeLabel })
                .on("click", AppMessage.ToggledList()).children(Icon(h, model.expanded ? "shrink" : "expand"))
            )
          ),
          visible.length === 0
            ? h.div.class("empty").children(model.filter === "Done" ? "No finished threads yet" : `No ${model.filter.toLowerCase()} threads`)
            : h.ul.key(model.filter).class("rows").attr("aria-label", "Threads")
              .onMount(RowMotion({
                returnIndex: model.returnId === null ? -1 : visible.findIndex((thread) => thread.id === model.returnId)
              }).pipe(Mount.map((never) => never)))
              .children(...visible.map((thread) => ThreadRow(h, thread)))
        )
      ),
      detail && h.main.class("detail").children(
        model.settingsOpen
          ? SettingsPanel(h, {
            props: { account, update },
            onEmit: { RequestedClose: () => AppMessage.RequestedCloseSettings() }
          })
          : selectedId !== null && ThreadPanel(h, {
            // A different thread is a fresh panel, with its own view.
            key: selectedId,
            props: { id: selectedId },
            onEmit: {
              RequestedClose: () => AppMessage.RequestedCloseThread(),
              Deleted: () => AppMessage.DeletedThread()
            }
          })
      )
    )
  }
})

export const App = AppNoDeps.pipe(
  Component.provide([
    GetSettings.layer,
    WatchSummaries.layer,
    WatchAccount.layer,
    WatchUpdate.layer,
    Layer.mergeAll(RunUpdate.layer, PickDefaultFolder.layer).pipe(Layer.provide(Bridge.layer))
  ])
)
