param(
    [string]$OutputDirectory = (Join-Path (Split-Path $PSScriptRoot) 'dist'),
    [string]$CliPath
)
$ErrorActionPreference = 'Stop'
$plugin = Join-Path $PSScriptRoot 'com.spm.peripherals.sdPlugin'
& (Join-Path $PSScriptRoot 'Test.ps1')
New-Item -Path $OutputDirectory -ItemType Directory -Force | Out-Null
$archive = Join-Path $OutputDirectory 'com.spm.peripherals.streamDeckPlugin'
if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive -Force }
if ($CliPath) {
    & node $CliPath pack $plugin --output $OutputDirectory --force --no-update-check
} else {
    & npx --yes --package=@elgato/cli@1.10.6 sd pack $plugin --output $OutputDirectory --force --no-update-check
}
if ($LASTEXITCODE) { throw 'Elgato CLI failed to package the Stream Deck plugin' }
if (!(Test-Path -LiteralPath $archive -PathType Leaf)) { throw 'Elgato CLI did not create the expected Stream Deck package' }
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    $entries = @($zip.Entries | ForEach-Object FullName)
    if (!$entries.Contains('com.spm.peripherals.sdPlugin/manifest.json')) { throw 'Package is missing the plugin manifest folder' }
}
finally { $zip.Dispose() }
$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  $(Split-Path -Leaf $archive)" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii
