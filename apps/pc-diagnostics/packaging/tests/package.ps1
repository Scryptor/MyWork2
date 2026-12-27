#requires -Version 7.4
# Только синтетические данные. Ни один файл образца не исполняется.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$pack = Split-Path $PSScriptRoot
. (Join-Path $pack 'package.ps1')

function Assert-Denied([string] $Label, [scriptblock] $Action, [string] $Expected = 'Комплект*') {
    try { & $Action | Out-Null }
    catch {
        if ($_.Exception.Message -notlike $Expected) { throw }
        $script:denied += 1
        return
    }
    throw "Проверка пропустила нарушение «$Label»."
}

# Образ PE32+ с записью импорта и каталогом конфигурации загрузчика.
function New-SampleImage([string] $Dll, [int] $Flags) {
    $data = [byte[]]::new(2048)
    $stream = [IO.MemoryStream]::new($data)
    $writer = [IO.BinaryWriter]::new($stream)
    try {
        $writer.Write([uint16]0x5a4d)
        $stream.Position = 60
        $writer.Write(128)
        $stream.Position = 128
        $writer.Write(0x4550)
        $writer.Write([uint16]0x8664)
        $writer.Write([uint16]1)
        $stream.Position = 148
        $writer.Write([uint16]240)
        $writer.Write([uint16]0x22)
        $writer.Write([uint16]0x20b)
        $stream.Position = 152 + 108
        $writer.Write(16)
        $stream.Position = 152 + 120
        $writer.Write(0x1000)
        $writer.Write(40)
        $stream.Position = 152 + 112 + 80
        $writer.Write(0x1100)
        $writer.Write(128)
        $stream.Position = 392
        $writer.Write([Text.Encoding]::ASCII.GetBytes('.rdata'))
        $stream.Position = 400
        $writer.Write(1536)
        $writer.Write(0x1000)
        $writer.Write(1536)
        $writer.Write(512)
        $stream.Position = 524
        $writer.Write(0x1040)
        $stream.Position = 576
        $writer.Write([Text.Encoding]::ASCII.GetBytes($Dll))
        $stream.Position = 768
        $writer.Write(128)
        $stream.Position = 768 + 78
        $writer.Write([uint16]$Flags)
        return ,$data
    } finally { $writer.Dispose() }
}

$denied = 0
$work = [IO.Directory]::CreateTempSubdirectory('mwdiag-').FullName
try {
    $root = Join-Path $work 'Учебная папка'
    $names = @(Get-Layout -Trial)
    foreach ($name in $names) {
        $path = Join-Path $root $name
        [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path)) | Out-Null
        [IO.File]::WriteAllText($path, 'Учебный файл')
    }
    foreach ($name in @('MyWorkDiagnostics.exe', 'components/load-worker.exe', 'components/probe/ProbeHost.exe')) {
        [IO.File]::WriteAllBytes((Join-Path $root $name), (New-SampleImage 'KERNEL32.dll' 0))
    }
    $runtime = Join-Path $root 'components/probe/ProbeHost.runtimeconfig.json'
    [IO.File]::WriteAllText($runtime, '{"runtimeOptions":{"tfm":"net10.0","includedFrameworks":[{"name":"Microsoft.NETCore.App","version":"10.0.16"}]}}')
    $hashes = Join-Path $root 'SHA256SUMS'
    [IO.File]::WriteAllText($hashes, (Get-Checksums $root $names))
    Assert-Package $root -Trial
    $first = Join-Path $work 'первая копия.zip'
    $other = Join-Path $work 'вторая копия.zip'
    Write-Package $root $first -Trial
    Write-Package $root $other -Trial
    if ((Get-FileHash $first).Hash -cne (Get-FileHash $other).Hash) { throw 'Архив не воспроизводится.' }
    & (Join-Path $pack 'check.ps1') -Archive $first -Trial
    Assert-Denied 'Пробная папка за подписанную' {
        Assert-Package $root -PublisherSha256 ('1' * 64)
    } 'Комплект содержит лишний файл.'
    if ($IsWindows) {
        Assert-Denied 'Пробный архив за подписанный' {
            & (Join-Path $pack 'check.ps1') -Archive $first -PublisherSha256 ('1' * 64)
        } 'Комплект содержит неизвестную, повторную или некорректную запись ZIP.'
    }
    Assert-Denied 'Чужая сумма' { & (Join-Path $pack 'check.ps1') -Archive $first -Trial -Sha256 ('0' * 64) }
    Assert-Denied 'Смешение режимов' { Assert-Package $root -Trial -PublisherSha256 ('1' * 64) }
    foreach ($name in @('components/probe/ProbeHost.exe','MyWorkDiagnostics.exe','components/load-worker.exe',
                         'components/probe/ProbeHost.dll','components/probe/hostfxr.dll','components/probe/coreclr.dll',
                         'components/probe/ProbeHost.deps.json','components/probe/ProbeHost.runtimeconfig.json',
                         'components/probe/LibreHardwareMonitorLib.dll','notices/THIRD-PARTY.txt','TRIAL.txt','SHA256SUMS')) {
        $path = Join-Path $root $name
        $original = [IO.File]::ReadAllBytes($path)
        [IO.File]::Delete($path)
        Assert-Denied "Нет $name" { Assert-Package $root -Trial }
        [IO.File]::WriteAllText($path, 'подмена')
        Assert-Denied "Подмена $name" { Assert-Package $root -Trial }
        [IO.File]::WriteAllBytes($path, $original)
    }
    $guiPath = Join-Path $root 'MyWorkDiagnostics.exe'
    $original = [IO.File]::ReadAllBytes($guiPath)
    [IO.File]::WriteAllBytes($guiPath, ($original + [Text.Encoding]::Unicode.GetBytes('runas')))
    [IO.File]::WriteAllText($hashes, (Get-Checksums $root $names))
    Assert-Denied 'Повышение в испытательном комплекте' { Assert-Package $root -Trial }
    [IO.File]::WriteAllBytes($guiPath, $original)
    $managed = Join-Path $root 'components/probe/ProbeHost.dll'
    $original = [IO.File]::ReadAllBytes($managed)
    foreach ($text in @('BenchCpu', '/Users/example/src', '/private/tmp/build', 'C:\Users\example\source')) {
        [IO.File]::WriteAllText($managed, $text)
        [IO.File]::WriteAllText($hashes, (Get-Checksums $root $names))
        Assert-Denied "Недопустимая сборка $text" { Assert-Package $root -Trial }
    }
    [IO.File]::WriteAllBytes($managed, $original)
    [IO.File]::WriteAllText($hashes, (Get-Checksums $root $names))
    foreach ($name in @('demo.mwdiag','test-receiver.exe','components/probe/extra.dll','test.pfx',
                         'keyboard.csv','old.zip','components/probe-bootstrap.exe','secret.txt','raw.pdb')) {
        $path = Join-Path $root $name
        [IO.File]::WriteAllText($path, 'Пример')
        Assert-Denied $name { Assert-Package $root -Trial }
        [IO.File]::Delete($path)
    }
    Assert-Package $root -Trial
    $pe = Join-Path $work 'образ.exe'
    foreach ($dll in @('libunwind.dll','libwinpthread-1.dll','VCRUNTIME140.dll','unknown.dll')) {
        [IO.File]::WriteAllBytes($pe, (New-SampleImage $dll 2048))
        Assert-Denied $dll { Assert-NativeImage $pe -Bootstrap }
    }
    [IO.File]::WriteAllBytes($pe, (New-SampleImage 'KERNEL32.dll' 0))
    Assert-Denied 'Нет DEPENDENTLOADFLAG' { Assert-NativeImage $pe -Bootstrap }
    [IO.File]::WriteAllBytes($pe, (New-SampleImage 'KERNEL32.dll' 2048))
    Assert-NativeImage $pe -Bootstrap
    if ($IsWindows) {
        Assert-Denied 'Нет подписи' { Assert-Publisher $pe ('1' * 64) } 'Комплект *подпис*'
    }
    foreach ($entry in @('../outside.txt','MyWorkDiagnostics/../outside.txt','MyWorkDiagnostics/secret.pfx',
                         'MyWorkDiagnostics/MyWorkDiagnostics.exe', 'MyWorkDiagnostics/Components/LOAD-worker.EXE')) {
        [IO.File]::Copy($first, $other, $true)
        $archive = [IO.Compression.ZipFile]::Open($other, 'Update')
        try {
            # Число записей то же, проверяется именно путь.
            $archive.GetEntry('MyWorkDiagnostics/TRIAL.txt').Delete()
            $stream = $archive.CreateEntry($entry).Open()
            try { $stream.WriteByte(42) } finally { $stream.Dispose() }
        } finally { $archive.Dispose() }
        Assert-Denied "Лишняя запись $entry" { & (Join-Path $pack 'check.ps1') -Archive $other -Trial }
    }
    "Проверка пройдена. Отклонено нарушений — $denied."
} finally { [IO.Directory]::Delete($work, $true) }
