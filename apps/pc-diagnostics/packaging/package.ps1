#requires -Version 7.4
. (Join-Path $PSScriptRoot 'image.ps1')

function Get-ProbeFiles {
    [IO.File]::ReadAllLines((Join-Path $PSScriptRoot 'probe-win-x64.txt'))
}

function Get-Layout([switch] $Trial) {
    'MyWorkDiagnostics.exe'
    'components/load-worker.exe'
    'notices/THIRD-PARTY.txt'
    if ($Trial) { 'TRIAL.txt' } else { 'components/probe-bootstrap.exe' }
    foreach ($file in Get-ProbeFiles) { "components/probe/$file" }
}

# Совпадает с pcd::package::package_hash. Имена сравниваются по байтам ASCII.
function Get-Checksums([string] $Root, [string[]] $Names) {
    $sorted = $Names.Clone()
    [Array]::Sort($sorted, [StringComparer]::Ordinal)
    $text = [Text.StringBuilder]::new()
    foreach ($name in $sorted) {
        $hash = (Get-FileHash -LiteralPath (Join-Path $Root $name) -Algorithm SHA256).Hash.ToLowerInvariant()
        $null = $text.Append($hash).Append('  ').Append($name).Append([char]10)
    }
    $text.ToString()
}

function Get-ListHash([string] $Root, [string[]] $Names) {
    $bytes = [Text.Encoding]::UTF8.GetBytes((Get-Checksums $Root $Names))
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
}

function Get-LayoutPin([string] $Root) {
    $files = @(Get-Layout | Where-Object { $_ -cne 'MyWorkDiagnostics.exe' })
    'MWDIAG-layout-v1=' + (Get-ListHash $Root $files)
}

function Assert-FileList([string] $Root, [string[]] $Names) {
    $expected = [Collections.Generic.HashSet[string]]::new($Names, [StringComparer]::Ordinal)
    $folders = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($name in $Names) {
        $index = $name.IndexOf('/')
        while ($index -ge 0) {
            $null = $folders.Add($name.Substring(0, $index))
            $index = $name.IndexOf('/', $index + 1)
        }
    }
    $total = 0L
    foreach ($item in Get-ChildItem -LiteralPath $Root -Force -Recurse) {
        $name = [IO.Path]::GetRelativePath($Root, $item.FullName).Replace('\','/')
        if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Комплект содержит ссылку.' }
        if ($item.PSIsContainer) {
            if (!$folders.Remove($name)) { throw 'Комплект содержит лишнюю папку.' }
        } else {
            if (!$expected.Remove($name)) { throw 'Комплект содержит лишний файл.' }
            $total += $item.Length
            if ($item.Length -le 0 -or $item.Length -gt 64MB -or $total -gt 512MB) {
                throw 'Комплект содержит пустой или слишком большой файл.'
            }
        }
    }
    if ($expected.Count -or $folders.Count) { throw 'Комплект неполон.' }
}

function Assert-Package([string] $Root, [switch] $Trial, [string] $PublisherSha256) {
    if ($Trial -and $PublisherSha256) { throw 'Комплект для испытаний проверяют без подписи издателя.' }
    $names = @(Get-Layout -Trial:$Trial)
    Assert-FileList $Root ($names + 'SHA256SUMS')
    $manifest = [IO.File]::ReadAllText((Join-Path $Root 'SHA256SUMS'))
    if ($manifest -cne (Get-Checksums $Root $names)) { throw 'Комплект изменён после упаковки.' }
    $probe = Join-Path $Root 'components/probe'
    try {
        $runtime = ([IO.File]::ReadAllText((Join-Path $probe 'ProbeHost.runtimeconfig.json')) | ConvertFrom-Json).runtimeOptions
        if ($runtime.tfm -cne 'net10.0' -or $runtime.includedFrameworks.Count -ne 1 -or
            $runtime.includedFrameworks[0].name -cne 'Microsoft.NETCore.App' -or
            $runtime.includedFrameworks[0].version -cne '10.0.16') { throw 'runtime' }
    } catch { throw 'Комплект не содержит ожидаемую автономную среду .NET.' }
    $gui = Join-Path $Root 'MyWorkDiagnostics.exe'
    $worker = Join-Path $Root 'components/load-worker.exe'
    $hostPath = Join-Path $probe 'ProbeHost.exe'
    Assert-PortableBytes ([IO.File]::ReadAllBytes((Join-Path $probe 'ProbeHost.dll')))
    $pin = ''
    if (!$Trial) {
        $boot = Join-Path $Root 'components/probe-bootstrap.exe'
        foreach ($image in @($gui, $worker, $boot, $hostPath)) { Assert-Publisher $image $PublisherSha256 }
        Assert-NativeImage $boot -Bootstrap
        $pin = Get-LayoutPin $Root
    }
    Assert-NativeImage $gui -Restricted:(!$Trial) -Layout $pin -TrialEntry:$Trial
    Assert-NativeImage $worker -Restricted:(!$Trial)
    Assert-NativeImage $hostPath
}

function Write-Package([string] $Root, [string] $Archive, [switch] $Trial) {
    [string[]]$names = @(Get-Layout -Trial:$Trial) + 'SHA256SUMS'
    [Array]::Sort($names, [StringComparer]::Ordinal)
    $zip = [IO.Compression.ZipFile]::Open($Archive, 'Create')
    try {
        foreach ($name in $names) {
            $entry = $zip.CreateEntry("MyWorkDiagnostics/$name", [IO.Compression.CompressionLevel]::Optimal)
            $entry.LastWriteTime = [DateTimeOffset]::new(2000,1,1,0,0,0,[TimeSpan]::Zero)
            $entry.ExternalAttributes = 0
            $output = $entry.Open()
            try {
                $inputFile = [IO.File]::OpenRead((Join-Path $Root $name))
                try { $inputFile.CopyTo($output) } finally { $inputFile.Dispose() }
            } finally { $output.Dispose() }
        }
    } finally { $zip.Dispose() }
}
