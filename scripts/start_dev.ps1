$ErrorActionPreference = 'Stop'

$veraUi = Join-Path $PSScriptRoot '..\ui'

. (Join-Path $PSScriptRoot 'windows_rust_env.ps1')

Push-Location -LiteralPath $veraUi
try {
    & npm.cmd run prepare:conpty
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    & '.\node_modules\.bin\tauri.cmd' dev @args
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
