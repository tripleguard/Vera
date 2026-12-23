$ErrorActionPreference = 'Stop'
$build = Join-Path $PSScriptRoot '..\build'
$package = Join-Path $build 'msvc-crt-x64.vsix'
$expected = '24a1c8dba0376d9b008ac2ba430d13c06664fc6f163511fd7866485030e289af'
$url = "https://download.visualstudio.microsoft.com/download/pr/3984a6ef-2ffc-4c07-962e-bf9e9b862819/$expected/Microsoft.VC.14.51.CRT.Redist.X64.base.vsix"
function Test-VeraRuntimePackage {
    if (!(Test-Path -LiteralPath $package -PathType Leaf)) { return $false }
    $stream = [IO.File]::OpenRead((Resolve-Path -LiteralPath $package).Path)
    $hasher = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($hasher.ComputeHash($stream)).Replace('-', '') -eq $expected
    } finally {
        $hasher.Dispose()
        $stream.Dispose()
    }
}
if (!(Test-VeraRuntimePackage)) {
    & curl.exe --fail --location --silent --show-error --retry 2 --output $package $url
    if ($LASTEXITCODE -ne 0) { throw 'Could not download the Microsoft Visual C++ runtime' }
}
if (!(Test-VeraRuntimePackage)) {
    throw 'Microsoft Visual C++ runtime package checksum mismatch'
}

$out = Join-Path $build 'msvc-runtime'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$prefix = 'Contents/VC/Redist/MSVC/14.51.36231/x64/Microsoft.VC145.CRT/'
$files = 'msvcp140.dll','vcruntime140.dll','vcruntime140_1.dll' | ForEach-Object { $prefix + $_ }
& tar.exe -xf $package -C $out --strip-components 7 @files
if ($LASTEXITCODE -ne 0) { throw 'Could not extract the app-local Visual C++ runtime' }
