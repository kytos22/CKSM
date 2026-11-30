$ErrorActionPreference = 'Stop'
$previousBuildId = $env:CORSAIR_BUILD_ID
$timestamp = [DateTime]::UtcNow.ToString("yyyyMMdd'T'HHmmssfff'Z'", [Globalization.CultureInfo]::InvariantCulture)
$suffix = [Guid]::NewGuid().ToString('N').Substring(0, 8)
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $env:CORSAIR_BUILD_ID = "$timestamp.$suffix"
    cargo build --locked --release --workspace --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { throw 'Windows x64 build failed' }
}
finally {
    $env:CORSAIR_BUILD_ID = $previousBuildId
    Pop-Location
}
