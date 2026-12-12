// Bundle the GPUI window before electron-builder signs the app. Keeping the
// existing outer app as the service host preserves its updater and keychain.
const fs = require("node:fs/promises")
const path = require("node:path")
const { execFileSync } = require("node:child_process")

module.exports = async ({ appOutDir, packager }) => {
  const name = packager.appInfo.productFilename
  const contents = path.join(appOutDir, name + ".app", "Contents")
  const ui = path.join(contents, "Helpers", name + ".app", "Contents")
  await fs.mkdir(path.join(ui, "MacOS"), { recursive: true })
  await fs.mkdir(path.join(ui, "Resources"), { recursive: true })
  const executable = path.join(ui, "MacOS", name)
  await fs.copyFile(path.resolve("native/target/release/future-of-ai-interface"), executable)
  execFileSync("lipo", [executable, "-verify_arch", "arm64"])
  const plist = path.join(contents, "Info.plist")
  const read = (key) => execFileSync("plutil", ["-extract", key, "raw", "-o", "-", plist], {encoding:"utf8"}).trim()
  const icon = read("CFBundleIconFile")
  await fs.copyFile(path.join(contents, "Resources", icon), path.join(ui, "Resources", icon))
  const info = {
    CFBundleExecutable: name, CFBundleName: name, CFBundleDisplayName: name,
    CFBundleIconFile: icon, CFBundlePackageType: "APPL",
    CFBundleIdentifier: read("CFBundleIdentifier") + ".window",
    CFBundleVersion: read("CFBundleVersion"),
    CFBundleShortVersionString: read("CFBundleShortVersionString"),
    NSHighResolutionCapable: true
  }
  execFileSync("plutil", ["-convert", "xml1", "-o", path.join(ui, "Info.plist"), "-"], {input:JSON.stringify(info)})
}
