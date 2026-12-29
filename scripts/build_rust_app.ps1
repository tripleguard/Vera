param([switch]$PrivateTinyASR)
$ErrorActionPreference = 'Stop'

$veraRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'windows_rust_env.ps1')
$veraFlags = @()
if ($env:CARGO_ENCODED_RUSTFLAGS) {
    $veraFlags += $env:CARGO_ENCODED_RUSTFLAGS.Split([char]31)
} elseif ($env:RUSTFLAGS) {
    $veraFlags += $env:RUSTFLAGS -split '\s+'
}
$veraRemaps = [ordered]@{
    $veraRoot = 'vera-src'
}
if ($env:USERPROFILE) { $veraRemaps[$env:USERPROFILE] = 'build-user' }
if ($env:CARGO_HOME) { $veraRemaps[$env:CARGO_HOME.TrimEnd('\', '/')] = 'cargo-home' }
foreach ($veraPath in $veraRemaps.Keys) {
    $veraFlags += "--remap-path-prefix=$veraPath=$($veraRemaps[$veraPath])"
    if ($veraPath.Contains('\')) {
        $veraFlags += "--remap-path-prefix=$($veraPath.Replace('\', '/'))=$($veraRemaps[$veraPath])"
    }
}
$env:CARGO_ENCODED_RUSTFLAGS = $veraFlags -join [char]31
$features = 'custom-protocol'
if ($PrivateTinyASR) {
    $features += ',tinyasr-package'
    $env:TAURI_CONFIG = '{"identifier":"ru.agentvera.desktop.tinyasrprivate","productName":"Vera"}'
}
& cargo.exe build --release --locked --manifest-path (Join-Path $veraRoot 'ui/src-tauri/Cargo.toml') --features $features
exit $LASTEXITCODE
