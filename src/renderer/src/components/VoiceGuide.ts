import type { Html } from "@effect/ui/html"
import { Icon } from "./icons.ts"

const commands = [
  ["Start a thread", "Build a landing page in the studio project."],
  ["Choose an agent", "Use Codex to review the landing page."],
  ["Plan first", "Plan a new settings page. Wait for my approval."],
  ["Use the screen", "Look at this error on my screen and fix it."],
  ["Check progress", "What’s the landing page thread working on?"],
  ["Review a request", "Allow it.", "Decline it."],
  ["Follow up", "Tell that thread to add a dark theme."],
  ["Stop work", "Stop the landing page thread."]
]

export const VoiceGuide = <M>(h: Html.H<M>, open: boolean, close: M) =>
  h.dialog.class("guide").modal(open).attrs({ "aria-label": "Voice guide", closedby: "any" }).on("cancel", close).children(
    h.header(
      h.h2("Voice guide"),
      h.button.class("icon-btn").attrs({ type: "button", "aria-label": "Close guide" })
        .on("click", close).children(Icon(h, "close"))
    ),
    h.p("Press ", h.kbd("Space"), " to start a conversation. Press it again to stop listening. Your threads keep running."),
    h.dl(...commands.map(([label, ...examples]) => h.div(
      h.dt(label), h.dd(examples.map((example) => `“${example}”`).join(" or "))
    ))),
    h.p("Click a thread to read it. Press ", h.kbd("Esc"), " to go back.")
  )
