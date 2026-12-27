$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($env:VERA_RUNTIME_ARCHIVE)
try {
    if ($archive.Entries.Count -gt 256) { exit 2 }
    # CUDA 12.4 b13729 contains 815 MiB of server binaries.
    $remaining = 896MB
    $names = [Collections.Generic.HashSet[string]]::new()
    $buffer = [byte[]]::new(65536)
    foreach ($entry in $archive.Entries) {
        $relative = $entry.FullName.Replace('\', '/')
        if ($relative -match '(^/|:|(?:^|/)\.\.(?:/|$))' -or
            (($entry.ExternalAttributes -shr 16) -band 0xF000) -eq 0xA000) { exit 3 }
        if ($relative.EndsWith('/')) { continue }
        $name = ($relative.Split('/')[-1]).ToLowerInvariant()
        if ($name -in @('vulkan-1.dll', 'vk_swiftshader.dll')) { continue }
        if ($name -ne 'llama-server.exe' -and !$name.EndsWith('.dll')) { continue }
        if ($name -notmatch '^[a-z0-9._-]+$' -or
            $name -match '^(con|prn|nul|aux|com[0-9]|lpt[0-9])\.' -or !$names.Add($name)) { exit 4 }
        $left = $entry.Length
        if ($left -gt $remaining) { exit 5 }
        $remaining -= $left
        $source = $entry.Open()
        try {
            # ZIP directory names never determine the destination path.
            $destination = [IO.File]::Open((Join-Path $env:VERA_RUNTIME_PAYLOAD $name), 'CreateNew', 'Write')
            try {
                while (($length = $source.Read($buffer, 0, $buffer.Length)) -gt 0) {
                    if ($length -gt $left) { exit 6 }
                    $left -= $length
                    $destination.Write($buffer, 0, $length)
                }
                if ($left -ne 0) { exit 6 }
                $destination.Flush($true)
            } finally { $destination.Dispose() }
        } finally { $source.Dispose() }
    }
} finally { $archive.Dispose() }
