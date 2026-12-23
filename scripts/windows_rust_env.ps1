if (!(Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
    # A terminal opened before Rustup was installed still has its old PATH.
    $veraCargoHome = $env:CARGO_HOME
    if (!$veraCargoHome) {
        $veraCargoHome = [Environment]::GetEnvironmentVariable('CARGO_HOME', 'User')
    }
    if (!$veraCargoHome) {
        $veraCargoHome = Join-Path $env:USERPROFILE '.cargo'
    }
    $veraInstalledCargo = Join-Path $veraCargoHome 'bin'
    if (Test-Path -LiteralPath (Join-Path $veraInstalledCargo 'cargo.exe') -PathType Leaf) {
        $env:Path = "$veraInstalledCargo;$env:Path"
    }
}

if (!(Get-Command cargo.exe -ErrorAction SilentlyContinue)) {
    $veraTools = Join-Path $PSScriptRoot '..\build\rust-toolchain'
    $veraCargo = Join-Path $veraTools 'cargo\bin'
    $veraLlvm = Join-Path $veraTools 'llvm\bin'
    $veraSdk = Get-ChildItem -LiteralPath (Join-Path $veraTools 'bin') -Directory -ErrorAction SilentlyContinue |
        Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'x64\rc.exe') } |
        Sort-Object Name -Descending | Select-Object -First 1

    if (!(Test-Path -LiteralPath (Join-Path $veraCargo 'cargo.exe')) -or
        !(Test-Path -LiteralPath (Join-Path $veraLlvm 'clang-cl.exe')) -or !$veraSdk) {
        throw 'Cargo is missing. Install Rust with the Windows MSVC toolchain and Microsoft C++ Build Tools, then reopen PowerShell.'
    }

    $veraTools = (Resolve-Path -LiteralPath $veraTools).Path
    $veraSdkBin = Join-Path $veraSdk.FullName 'x64'
    $env:RUSTUP_HOME = "$veraTools\rustup"
    $env:CARGO_HOME = "$veraTools\cargo"
    $env:Path = "$veraCargo;$veraSdkBin;$veraLlvm;$env:Path"
    $env:LIB = "$veraTools\windows\crt\lib\x86_64;$veraTools\windows\sdk\lib\um\x86_64;$veraTools\windows\sdk\lib\ucrt\x86_64"
    $env:INCLUDE = "$veraTools\windows\crt\include;$veraTools\windows\sdk\include\ucrt;$veraTools\windows\sdk\include\um;$veraTools\windows\sdk\include\shared"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = Join-Path $veraLlvm 'lld-link.exe'
    $env:CC = Join-Path $veraLlvm 'clang-cl.exe'
    $env:CXX = $env:CC
    $env:AR = Join-Path $veraLlvm 'llvm-lib.exe'
}
