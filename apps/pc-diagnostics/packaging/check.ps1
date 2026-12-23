#requires -Version 7.4
param(
    [Parameter(Mandatory)] [string] $Archive,
    [switch] $Trial,
    [string] $PublisherSha256,
    [string] $Sha256
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'package.ps1')

$source = (Get-Item -LiteralPath $Archive -Force).FullName
if (!$Trial -and (!$IsWindows -or $PublisherSha256 -notmatch '\A[0-9a-f]{64}\z')) {
    throw 'Комплект выпуска требует Windows и заранее известный SHA-256 издателя.'
}
$stream = [IO.File]::OpenRead($source)
try {
    if ($stream.Length -gt 512MB) { throw 'Комплект слишком велик.' }
    $digest = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($stream))
    if ($Sha256 -and $digest -ne $Sha256) { throw 'Комплект не совпал с указанной суммой ZIP.' }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, 'Read')
    $root = [IO.Directory]::CreateTempSubdirectory('mwdiag-').FullName
    try {
        $files = [Collections.Generic.Dictionary[string,string]]::new([StringComparer]::Ordinal)
        foreach ($name in (@(Get-Layout -Trial:$Trial) + 'SHA256SUMS')) {
            $files.Add("MyWorkDiagnostics/$name", $name)
        }
        $total = 0L
        $buffer = [byte[]]::new(65536)
        if ($zip.Entries.Count -ne $files.Count) { throw 'Комплект содержит неверное число записей ZIP.' }
        foreach ($entry in $zip.Entries) {
            $name = $null
            if (!$files.Remove($entry.FullName, [ref]$name) -or $entry.Length -le 0 -or $entry.Length -gt 64MB -or
                ($entry.ExternalAttributes -band 0x410) -ne 0 -or
                (($entry.ExternalAttributes -shr 16) -band 0xf000) -notin @(0,0x8000)) {
                throw 'Комплект содержит неизвестную, повторную или некорректную запись ZIP.'
            }
            # Путь получается только из локального списка, не из имени в ZIP.
            $path = Join-Path $root $name
            $null = [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path))
            $inputFile = $entry.Open()
            try {
                $outFile = [IO.File]::Open($path, 'CreateNew', 'Write', 'None')
                try {
                    while (($n = $inputFile.Read($buffer, 0, $buffer.Length)) -gt 0) {
                        $total += $n
                        if ($outFile.Position + $n -gt $entry.Length -or $total -gt 512MB) { throw 'Комплект превысил лимит.' }
                        $outFile.Write($buffer, 0, $n)
                    }
                    if ($outFile.Position -ne $entry.Length) { throw 'Комплект обрезан.' }
                } finally { $outFile.Dispose() }
            } finally { $inputFile.Dispose() }
        }
        Assert-Package $root -Trial:$Trial -PublisherSha256 $PublisherSha256
        $mode = if ($Trial) { 'Испытательный комплект без повышения прав' } else { 'Подписанный комплект' }
        "$mode. Файлов — $($zip.Entries.Count), байт в ZIP — $($stream.Length), распаковано — $total."
        "SHA-256 ZIP — $digest"
    } finally {
        $zip.Dispose()
        [IO.Directory]::Delete($root, $true)
    }
} finally { $stream.Dispose() }
