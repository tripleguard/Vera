$ErrorActionPreference = 'Stop'
$veraVersion = '1.25.261109001'
$veraHash = '3D77F535DF848E44225C2A8912AC844FECB23F3057732B639F3034B587496F09'
$veraRoot = Join-Path $PSScriptRoot '..\build\conpty'
$veraOutput = Join-Path $veraRoot 'x64'
$veraMarker = Join-Path $veraOutput $veraVersion
function Get-VeraPackageHash([string] $Path) {
    $veraHasher = [System.Security.Cryptography.SHA256]::Create()
    $veraStream = [IO.File]::OpenRead($Path)
    try {
        return [BitConverter]::ToString($veraHasher.ComputeHash($veraStream)).Replace('-', '')
    } finally {
        $veraStream.Dispose()
        $veraHasher.Dispose()
    }
}
if ((Test-Path -LiteralPath $veraMarker) -and
    (Test-Path -LiteralPath (Join-Path $veraOutput 'conpty.dll')) -and
    (Test-Path -LiteralPath (Join-Path $veraOutput 'OpenConsole.exe'))) {
    exit 0
}

New-Item -ItemType Directory -Force -Path $veraOutput | Out-Null
$veraZip = Join-Path $veraRoot "conpty-$veraVersion.zip"
if (!(Test-Path -LiteralPath $veraZip) -or (Get-VeraPackageHash $veraZip) -ne $veraHash) {
    $veraUrl = "https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/$veraVersion/microsoft.windows.console.conpty.$veraVersion.nupkg"
    & curl.exe --fail --location --silent --show-error --retry 2 --output $veraZip $veraUrl
    if ($LASTEXITCODE -ne 0) { throw 'Could not download Microsoft ConPTY' }
}
if ((Get-VeraPackageHash $veraZip) -ne $veraHash) {
    throw 'Microsoft ConPTY package checksum did not match'
}
$veraDll = 'runtimes/win-x64/native/conpty.dll'
$veraHost = 'build/native/runtimes/x64/OpenConsole.exe'
& tar.exe -xf $veraZip -C $veraRoot $veraDll $veraHost
if ($LASTEXITCODE -ne 0) { throw 'Could not extract Microsoft ConPTY' }
Copy-Item -LiteralPath (Join-Path $veraRoot $veraDll),(Join-Path $veraRoot $veraHost) -Destination $veraOutput -Force
New-Item -ItemType File -Path $veraMarker -Force | Out-Null
