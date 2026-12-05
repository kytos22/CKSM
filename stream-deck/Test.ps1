$ErrorActionPreference = 'Stop'
$plugin = Join-Path $PSScriptRoot 'com.spm.peripherals.sdPlugin'
$manifest = Get-Content -Raw (Join-Path $plugin 'manifest.json') | ConvertFrom-Json
if ($manifest.UUID -ne 'com.spm.peripherals') { throw 'Unexpected Stream Deck plugin UUID' }
foreach ($path in @($manifest.CodePath, ($manifest.CategoryIcon + '.png'), ($manifest.Icon + '.png'), $manifest.Actions.PropertyInspectorPath, ($manifest.Actions.Icon + '.png'), ($manifest.Actions.States.Image + '.png'))) {
    $resolved = Join-Path $plugin $path
    if (!(Test-Path -LiteralPath $resolved -PathType Leaf)) { throw "Manifest asset is missing: $path" }
}
foreach ($file in @('plugin.mjs', 'key-image.mjs', 'settings.js', 'inspector.js')) {
    & node --check (Join-Path $plugin $file)
    if ($LASTEXITCODE) { throw "JavaScript syntax check failed: $file" }
}
Push-Location $plugin
try {
    & node --input-type=module -e "import('./settings.js').then(() => { const s=globalThis.SpmDeckSettings; for (const lang of ['en','es']) { if (!s.strings[lang] || !s.display(null,s.normalizeSettings({}),lang).title) process.exit(1); } })"
    if ($LASTEXITCODE) { throw 'Plugin settings smoke check failed' }
}
finally { Pop-Location }
