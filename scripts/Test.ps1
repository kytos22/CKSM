$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    cargo fmt --all -- --check
    if ($LASTEXITCODE) { throw 'Encontrado código sin formatear' }
    cargo clippy --locked --workspace --all-targets -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy falló' }
    cargo test --locked --workspace
    if ($LASTEXITCODE) { throw 'Las pruebas fallaron' }
}
finally { Pop-Location }
