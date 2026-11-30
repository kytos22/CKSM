param(
    [string]$OutputDirectory = (Join-Path (Split-Path $PSScriptRoot) 'dist'),
    [string]$BinaryDirectory
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
if (!$BinaryDirectory) {
    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repo 'target' }
    $BinaryDirectory = Join-Path $targetDir 'x86_64-pc-windows-msvc/release'
}
New-Item -Path $OutputDirectory -ItemType Directory -Force | Out-Null
$bundle = Join-Path $OutputDirectory 'corsair-k70-windows-x64'
New-Item -Path $bundle -ItemType Directory -Force | Out-Null
$licenses = Join-Path $bundle 'licenses'
New-Item -Path $licenses -ItemType Directory -Force | Out-Null
foreach ($file in @('corsair-cli.exe', 'corsair-gui.exe')) {
    Copy-Item -LiteralPath (Join-Path $BinaryDirectory $file) -Destination $bundle
}
$versionLine = & (Join-Path $bundle 'corsair-cli.exe') --version
if ($LASTEXITCODE -or $versionLine -notmatch '^corsair-cli (\S+)$') {
    throw 'No se pudo leer la versión de la compilación'
}
Set-Content -LiteralPath (Join-Path $bundle 'VERSION.txt') -Value $Matches[1] -Encoding ascii
foreach ($file in @('README.md', 'PROTOCOL.md', 'COMPATIBILITY.md', 'CAPTURES.md', 'LICENSE', 'THIRD_PARTY_LICENSES.md')) {
    Copy-Item -LiteralPath (Join-Path $repo $file) -Destination $bundle
}
Copy-Item -LiteralPath (Join-Path $repo 'notices') -Destination $licenses -Recurse -Force

Push-Location $repo
try {
    $lines = cargo tree --locked --target x86_64-pc-windows-msvc --edges normal,build --prefix none --format '{p}|{l}'
    if ($LASTEXITCODE) { throw 'No se pudieron resolver los avisos de dependencias' }
}
finally { Pop-Location }

$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$registries = @(Get-ChildItem (Join-Path $cargoHome 'registry/src') -Directory)
$index = foreach ($line in $lines) {
    if ($line -notmatch '^([A-Za-z0-9_-]+) v([A-Za-z0-9.+_-]+)\|(.+?)(?: \(\*\))?$') { continue }
    $name, $version, $license = $Matches[1], $Matches[2], $Matches[3]
    $crate = "$name-$version"
    $source = $registries | ForEach-Object { Join-Path $_.FullName $crate } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Container } |
        Select-Object -First 1
    if (!$source) { throw "Dependencia ausente en el caché de Cargo: $crate" }
    $destination = Join-Path $licenses $crate
    $notices = Get-ChildItem -LiteralPath $source -File -Recurse |
        Where-Object Name -Match '(?i)^(licen[cs]e|copying|notice|copyright|unlicense|ofl|ubuntu font licence|ulf)([._-]|$)'
    foreach ($notice in $notices) {
        $relative = [IO.Path]::GetRelativePath($source, $notice.FullName)
        $target = Join-Path $destination $relative
        New-Item -Path (Split-Path $target) -ItemType Directory -Force | Out-Null
        Copy-Item -LiteralPath $notice.FullName -Destination $target -Force
    }
    "$crate | $license | https://crates.io/crates/$name/$version"
}
$index | Sort-Object -Unique | Set-Content -LiteralPath (Join-Path $licenses 'INDEX.txt') -Encoding utf8
$archive = Join-Path $OutputDirectory 'corsair-k70-windows-x64.zip'
tar.exe -a -cf $archive -C $OutputDirectory 'corsair-k70-windows-x64'
if ($LASTEXITCODE) { throw 'No se pudo generar el ZIP portable' }
$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  corsair-k70-windows-x64.zip" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii
