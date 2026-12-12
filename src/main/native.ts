import { app, type BrowserWindow, dialog, ipcMain } from "electron"
import { spawn } from "node:child_process"
import * as path from "node:path"
import { createInterface } from "node:readline"

export const native = app.isPackaged || process.argv.includes("--gpui-engine")
export let nativeFocused = true
export let nativeVisible = true
let activate: (() => void) | undefined
export function activateNative() {
  activate?.()
}

// Development starts the UI first. In a release the installed app owns the
// updater, starts the UI and keeps its service window hidden. Use private
// inherited pipes in both directions. No local server or shared credentials.
export function attachNative(window: BrowserWindow) {
  const ui = app.isPackaged
    ? spawn(path.join(process.resourcesPath, "../Helpers/Future of AI Interface.app/Contents/MacOS/Future of AI Interface"),
      ["--gpui-window"], { stdio: ["pipe", "pipe", "inherit"] })
    : undefined
  const input = ui?.stdout ?? process.stdin
  const output = ui?.stdin ?? process.stdout
  const quit = () => app.quit()
  ui?.once("error", (error) => {
    dialog.showErrorBox("The window could not open", error.message)
    quit()
  })
  ui?.once("exit", quit)
  window.webContents.once("render-process-gone", quit)
  output.on("error", quit)
  input.on("end", quit)
  const send = (data: unknown) => {
    if (!output.destroyed) output.write("fai:" + JSON.stringify(data) + "\n")
  }
  activate = () => send({ _tag: "Activate" })
  ipcMain.on("native:event", (event, data: unknown) => {
    if (event.senderFrame === window.webContents.mainFrame) send(data)
  })
  ipcMain.once("native:ready", (event) => {
    if (event.senderFrame !== window.webContents.mainFrame) return
    createInterface({ input }).on("line", (line) => {
      if (!line.startsWith("fai:")) return
      const command = JSON.parse(line.slice(4))
      if (command.name === "focus") nativeFocused = command.payload === true
      if (command.name === "visible") {
        nativeVisible = command.payload === true
        return
      }
      if (!window.isDestroyed()) window.webContents.send("native:command", command)
    })
  })
}
