# Генерируем из фактически разрешённых пакетов. Инструменты сборки, тесты,
# альтернативные платформы и исключённые зависимости в комплект не попадают.
function Get-ComponentNotice([string] $Label, [string] $License, [string] $Source, [string] $Directory, [switch] $Included) {
    $files = @(Get-ChildItem -LiteralPath $Directory -File | Where-Object {
        $_.Name -match '^(LICENSE|COPYING|NOTICE|THIRD-PARTY-NOTICES)' -and !$_.LinkType
    } | Sort-Object Name)
    $summary = "$Label — $License — $Source"
    if (!$files.Count -and !$Included) {
        $message = "Проверьте условия $Label. В пакете нет отдельного текста лицензии."
        Write-Warning $message
        $summary += [Environment]::NewLine + $message
    }
    [pscustomobject]@{ Summary = $summary; Files = $files }
}

function Get-NuGetNotice([string] $Id, [string] $Version, [string] $Directory) {
    $file = Join-Path $Directory "$($Id.ToLowerInvariant()).nuspec"
    $info = ([xml][IO.File]::ReadAllText($file)).package.metadata
    $license = if ($info['license']) { $info['license'].InnerText }
    if (!$license) { $license = 'Условия указаны автором пакета' }
    $source = "https://www.nuget.org/packages/$Id/$Version"
    $repository = $info['repository']
    if ($repository -and $repository.GetAttribute('url')) {
        $source += [Environment]::NewLine + $repository.GetAttribute('url')
        if ($repository.GetAttribute('commit')) { $source += '/tree/' + $repository.GetAttribute('commit') }
    }
    $label = "$Id $Version"
    if ($info['copyright']) { $label += ' — ' + $info['copyright'].InnerText }
    Get-ComponentNotice $label $license $source $Directory -Included:($license -eq 'MPL-2.0')
}

function Write-Notices([string] $Root, [string] $Target, $Metadata) {
    $text = [Text.StringBuilder]::new()
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    function Add-Section([string] $Heading, [string] $Body) {
        $null = $text.AppendLine().AppendLine($Heading).AppendLine()
        $null = $text.AppendLine($Body.Trim())
    }
    function Add-Notice([string] $Heading, [string] $File) {
        $body = [IO.File]::ReadAllText($File)
        if ($seen.Add($body)) { Add-Section $Heading $body }
    }

    $null = $text.AppendLine('MyWork Diagnostics · условия и уведомления сторонних авторов')
    $null = $text.AppendLine('Указанные ниже лицензии относятся только к соответствующим сторонним компонентам.')
    $tree = & cargo +1.95.0 tree --locked --offline --target $Target --prefix none --edges normal,no-proc-macro
    if ($LASTEXITCODE) { throw 'Не удалось определить компоненты Rust.' }
    $packages = @{}
    foreach ($item in $Metadata.packages) { $packages["$($item.name) v$($item.version)"] = $item }
    $keys = [Collections.Generic.SortedSet[string]]::new([StringComparer]::Ordinal)
    foreach ($line in $tree) {
        if ($line.StartsWith('mw-pc-diagnostics ')) { continue }
        $null = $keys.Add($line.Replace(' (*)', ''))
    }
    foreach ($key in $keys) {
        $item = $packages[$key]
        $source = Split-Path $item.manifest_path
        $note = Get-ComponentNotice $key $item.license "https://crates.io/crates/$($item.name)/$($item.version)" $source
        $null = $text.AppendLine($note.Summary)
        foreach ($license in $note.Files) { Add-Notice "$key · $($license.Name)" $license.FullName }
    }
    $sysroot = & rustc +1.95.0 --print sysroot
    if ($LASTEXITCODE) { throw 'Не найдена стандартная библиотека Rust.' }
    $rust = Join-Path $sysroot 'share/doc/rust'
    $html = [IO.File]::ReadAllText((Join-Path $rust 'COPYRIGHT-library.html'))
    Add-Section 'Rust 1.95.0 — https://www.rust-lang.org/' ([Net.WebUtility]::HtmlDecode(($html -replace '<[^>]*>','')))
    foreach ($file in Get-ChildItem -LiteralPath (Join-Path $rust 'licenses') -Filter '*.txt' | Sort-Object Name) {
        Add-Notice "Rust · $($file.Name)" $file.FullName
    }
    if ($Target -eq 'x86_64-pc-windows-gnullvm') {
        $toolchain = Split-Path (Split-Path $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_LINKER)
        Add-Notice 'LLVM-MinGW — https://github.com/mstorsjo/llvm-mingw' (Join-Path $toolchain 'LICENSE.TXT')
        $runtime = Join-Path $toolchain 'x86_64-w64-mingw32/share/mingw32'
        foreach ($file in @('COPYING','COPYING.MinGW-w64.txt','COPYING.MinGW-w64-runtime.txt','COPYING.winpthreads.txt')) {
            Add-Notice "MinGW-w64 · $file" (Join-Path $runtime $file)
        }
    }

    $dependencies = [IO.File]::ReadAllText((Join-Path $Root 'components/probe/ProbeHost.deps.json')) | ConvertFrom-Json -AsHashtable
    $null = $text.AppendLine('Сборщик .NET. Исходный код неизменённых библиотек доступен по ссылкам на соответствующие версии.')
    $libraries = @($dependencies.libraries.Keys) + 'Microsoft.NETCore.App.Host.win-x64/10.0.16'
    foreach ($key in $libraries) {
        if ($key.StartsWith('ProbeHost/')) { continue }
        $id, $version = $key.Replace('runtimepack.','').Split('/')
        $package = $id.ToLowerInvariant()
        $dir = Join-Path $env:NUGET_PACKAGES $package $version
        $note = Get-NuGetNotice $id $version $dir
        $null = $text.AppendLine($note.Summary)
        foreach ($license in $note.Files) { Add-Notice "$key · $($license.Name)" $license.FullName }
    }
    Add-Section 'LibreHardwareMonitorLib' @'
Copyright (C) LibreHardwareMonitor and Contributors.
Partial Copyright (C) Michael Möller <mmoeller@openhardwaremonitor.org> and Contributors.
Встроенные модули PawnIO 0.1.6 сохранены в библиотеке без изменений и не активируются программой.
https://github.com/namazso/PawnIO.Modules/releases/tag/0.1.6
https://github.com/namazso/PawnIO.Modules/tree/0.1.6
'@
    Add-Notice 'MPL-2.0' (Join-Path $PSScriptRoot 'notices/MPL-2.0.txt')
    Add-Notice 'PawnIO.Modules 0.1.6 · LGPL-2.1' (Join-Path $PSScriptRoot 'notices/LGPL-2.1.txt')
    [IO.File]::WriteAllText((Join-Path $Root 'notices/THIRD-PARTY.txt'), $text.ToString().ReplaceLineEndings([string][char]10))
}
