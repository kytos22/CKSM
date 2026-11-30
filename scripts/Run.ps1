param([switch]$Cli)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
$name = if ($Cli) { 'corsair-cli.exe' } else { 'corsair-gui.exe' }
$binary = Join-Path $targetDir "x86_64-pc-windows-msvc/release/$name"
if (!(Test-Path -LiteralPath $binary -PathType Leaf)) {
    throw 'Ejecuta scripts/Build.ps1 antes de abrir la aplicación.'
}
& $binary @args
if ($LASTEXITCODE) { exit $LASTEXITCODE }
