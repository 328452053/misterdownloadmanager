# Builds the browser extension for each browser family from extension/ (one background.js):
#   target/extension/chromium/  - manifest.json (Chrome, Edge, Brave, Opera, Vivaldi; load unpacked)
#   target/extension/firefox/   - manifest.firefox.json as manifest.json
#   target/extension/safari/    - manifest.safari.json as manifest.json (a folder only: tools/safari
#                                 builds it into the app as Safari's extension, macOS)
#   target/extension/mdm-chromium.zip - the chromium folder, zipped (a release download: unzip it
#                                       and load the folder unpacked)
#   target/extension/mdm-firefox.xpi  - the firefox folder, zipped (Firefox needs it signed by AMO
#                                       to install for good; about:debugging loads it unsigned)
#   target/extension/mdm-chrome-store.zip - what is uploaded to the Chrome Web Store (see below)
# Every manifest gets the app's version (tools/release/version.py, from Cargo.toml), so an
# extension and its app always match: `version` is numbers only (`addon`: 0.6.0 for a release,
# 0.5.65535.1 for 0.6.0-pre.1, below its release), and Chromium's and Safari's add `version_name`
# (0.6.0-pre.1) for a pre-release; Firefox has no version_name, the extension decodes the number.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$src = Join-Path $root "extension"
# Joined part by part: .NET (the zips below) takes a backslash literally on Linux and macOS.
$out = Join-Path (Join-Path $root "target") "extension"
# Python is python3 on Linux and macOS, python on Windows (where python3 may be the Store's stub).
function Find-Python {
  foreach ($name in "python3", "python") {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) { continue }
    try { & $name -c "import sys; sys.exit(sys.version_info < (3, 10))" 2>$null } catch { continue }
    if ($LASTEXITCODE -eq 0) { return $name }
  }
  throw "Python 3.10 or later is needed (tools/release/version.py)"
}
$python = Find-Python
$forms = & $python (Join-Path (Join-Path (Join-Path $root "tools") "release") "version.py") json | Out-String | ConvertFrom-Json
if ($LASTEXITCODE -or -not $forms.addon) { throw "tools/release/version.py: no version" }
$version = $forms.display
foreach ($kind in "chromium", "firefox", "safari") {
  $dir = Join-Path $out $kind
  if (Test-Path $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
  New-Item -ItemType Directory -Force $dir | Out-Null
  # The background part; the download button over videos and the Alt-click watcher (content
  # scripts in every page); the toolbar button's popup (its shared pieces, its Downloads tab).
  foreach ($f in "background.js", "video.js", "page.js", "popup.html", "popup.css", "popup.js", "popup-ui.js", "popup-downloads.js") {
    Copy-Item (Join-Path $src $f) $dir
  }
  # Safari reads background.js in the Mac's own encoding, not UTF-8: on a Chinese Mac a dash in a
  # pattern took the bracket after it along, and the whole script was a syntax error (#3700). Its
  # scripts go without a character that encodings write differently: each as \uXXXX, which means
  # the same in a text, a pattern and a comment.
  if ($kind -eq "safari") {
    foreach ($f in Get-ChildItem -LiteralPath $dir -Filter "*.js" -File) {
      $text = [IO.File]::ReadAllText($f.FullName, [Text.Encoding]::UTF8)
      $text = [regex]::Replace($text, "[^\x00-\x7F]", { param($m) "\u{0:x4}" -f [int][char]$m.Value })
      [IO.File]::WriteAllText($f.FullName, $text, [Text.Encoding]::ASCII)
    }
  }
  Copy-Item (Join-Path $src "icons") (Join-Path $dir "icons") -Recurse
  # Its texts in the browser's language (tools/extension/locales.py).
  Copy-Item (Join-Path $src "_locales") (Join-Path $dir "_locales") -Recurse
  # Sinhala is Firefox's alone: Chrome and Safari have no Sinhala, and the Chrome Web Store and
  # Edge Add-ons check the locales a package carries when it is uploaded.
  if ($kind -ne "firefox" -and (Test-Path (Join-Path $dir "_locales/si"))) {
    Remove-Item -LiteralPath (Join-Path $dir "_locales/si") -Recurse -Force
  }
  # Norwegian: Chrome takes only "no", Firefox looks for "nb" (Bokmål) as its users' browsers say.
  if ($kind -eq "firefox" -and (Test-Path (Join-Path $dir "_locales/no"))) {
    Copy-Item (Join-Path $dir "_locales/no") (Join-Path $dir "_locales/nb") -Recurse
  }
  $manifest = switch ($kind) { "firefox" { "manifest.firefox.json" } "safari" { "manifest.safari.json" } default { "manifest.json" } }
  $json = Get-Content (Join-Path $src $manifest) -Raw
  # The first "version" only (the manifest's own); its version_name right after it.
  $named = if ($forms.addon_name -and $kind -ne "firefox") { ",`n    `"version_name`": `"$($forms.addon_name)`"" } else { "" }
  $json = ([regex]'("version"\s*:\s*)"[^"]*"').Replace($json, "`${1}`"$($forms.addon)`"$named", 1)
  [IO.File]::WriteAllText((Join-Path $dir "manifest.json"), $json, (New-Object Text.UTF8Encoding $false))
}
# The Chrome Web Store's copy of the chromium folder. The store signs it with its own key (it
# refuses a manifest that carries "key"; the native host knows both IDs).
$store = Join-Path $out "chrome-store"
if (Test-Path $store) { Remove-Item -LiteralPath $store -Recurse -Force }
Copy-Item (Join-Path $out "chromium") $store -Recurse
$manifest = Get-Content (Join-Path $store "manifest.json") -Raw | ConvertFrom-Json
$manifest.PSObject.Properties.Remove("key")
$json = $manifest | ConvertTo-Json -Depth 10
[IO.File]::WriteAllText((Join-Path $store "manifest.json"), $json, (New-Object Text.UTF8Encoding $false))
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
# The zips have manifest.json at their root. Entries are named with "/" as zip requires
# (Windows PowerShell's CreateFromDirectory writes "\", which Firefox rejects).
foreach ($pair in @(@("chromium", "mdm-chromium.zip"), @("firefox", "mdm-firefox.xpi"), @("chrome-store", "mdm-chrome-store.zip"))) {
  $dir = (Resolve-Path (Join-Path $out $pair[0])).Path
  $zip = Join-Path $out $pair[1]
  if (Test-Path $zip) { Remove-Item -LiteralPath $zip -Force }
  $archive = [System.IO.Compression.ZipFile]::Open($zip, [System.IO.Compression.ZipArchiveMode]::Create)
  try {
    foreach ($f in Get-ChildItem -LiteralPath $dir -Recurse -File | Sort-Object FullName) {
      $name = $f.FullName.Substring($dir.Length).TrimStart('\', '/').Replace('\', '/')
      [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.FullName, $name)
    }
  } finally { $archive.Dispose() }
}
"built $out (chromium, firefox, safari, chrome-store, mdm-chromium.zip, mdm-firefox.xpi, mdm-chrome-store.zip; version $version, add-on $($forms.addon))"
