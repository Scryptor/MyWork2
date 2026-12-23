#requires -Version 7.4
param(
    [ValidateSet('x86_64-pc-windows-msvc','x86_64-pc-windows-gnullvm')]
    [string] $Target = 'x86_64-pc-windows-msvc',
    [switch] $Trial,
    [string] $OutputDirectory = (Join-Path ([IO.Path]::GetTempPath()) 'MyWorkDiagnostics'),
    [string] $PublisherSha256,
    [string] $SignerPath
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'package.ps1')
. (Join-Path $PSScriptRoot 'notices.ps1')

if (!$Trial -and (!$IsWindows -or $Target -ne 'x86_64-pc-windows-msvc' -or
    $PublisherSha256 -notmatch '\A[0-9a-f]{64}\z' -or !$SignerPath -or
    ![IO.Path]::IsPathFullyQualified($SignerPath) -or $SignerPath -notlike '*.exe' -or ![IO.File]::Exists($SignerPath))) {
    throw 'Выпуск требует Windows x64, MSVC, SHA-256 издателя и путь к доверенной программе подписи.'
}
if ($Trial -and ($PublisherSha256 -or $SignerPath)) { throw 'Пробный пакет собирают без параметров подписи.' }
if (!$env:NUGET_PACKAGES) { throw 'Укажите NUGET_PACKAGES с предварительно загруженными пакетами .NET.' }
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
$work = [IO.Directory]::CreateTempSubdirectory('mwdiag-build-').FullName
$root = Join-Path $work 'MyWorkDiagnostics'
$probe = Join-Path $root 'components/probe'
$worker = Join-Path $root 'components/load-worker.exe'
$bootstrap = Join-Path $root 'components/probe-bootstrap.exe'
$gui = Join-Path $root 'MyWorkDiagnostics.exe'

function Sign-Image([string] $Path) {
    # Доверенный инструмент оператора подписывает файл на месте.
    # Скрипт не получает закрытый ключ и не выбирает сертификат сам.
    & $SignerPath $Path
    if ($LASTEXITCODE) { throw 'Не удалось подписать компонент.' }
    Assert-Publisher $Path $PublisherSha256
}

function Build-Images([string[]] $Names) {
    $options = foreach ($name in $Names) { '--bin'; $name }
    if (!$Trial) { $options += @('--features','signed-package') }
    & cargo +1.95.0 build --release --locked --offline --target $Target @options
    if ($LASTEXITCODE) { throw 'Не удалось собрать нативные компоненты.' }
    foreach ($name in $Names) {
        $path = if ($name -eq 'MyWorkDiagnostics') { $gui } else { Join-Path $root "components/$name.exe" }
        [IO.File]::Copy((Join-Path $metadata.target_directory "$Target/release/$name.exe"), $path)
    }
}

$previous = @{}
Push-Location (Split-Path $PSScriptRoot)
try {
    foreach ($name in @('MWDIAG_PUBLISHER_SHA256','MWDIAG_PROBE_SHA256','MWDIAG_BOOTSTRAP_SHA256',
                        'MWDIAG_WORKER_SHA256','MWDIAG_LAYOUT_SHA256','CARGO_ENCODED_RUSTFLAGS')) {
        $previous[$name] = [Environment]::GetEnvironmentVariable($name)
        [Environment]::SetEnvironmentVariable($name, $null)
    }
    $metadata = & cargo +1.95.0 metadata --locked --offline --format-version 1 --filter-platform $Target | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Не удалось открыть зафиксированный граф Cargo.' }
    $version = ($metadata.packages | Where-Object name -eq 'mw-pc-diagnostics').version
    if ($version -notmatch '\A\d+\.\d+\.\d+\z') { throw 'Неизвестная версия программы.' }
    $suffix = if ($Trial) { '-trial' } else { '' }
    $name = "MyWorkDiagnostics-$version-win-x64$suffix.zip"
    $archive = Join-Path $work $name
    $result = Join-Path $destination $name
    if (Test-Path -LiteralPath $result) { throw 'ZIP с таким названием уже существует. Выберите другую папку.' }

    $flags = @('-C','target-feature=+crt-static','-C','strip=symbols')
    if ($Target -eq 'x86_64-pc-windows-gnullvm') {
        # Сохранить путь к статическому libunwind из окружения LLVM-MinGW.
        if ($env:CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS) {
            $flags += $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNULLVM_RUSTFLAGS.Trim() -split '\s+'
        }
        $flags += @('-C','link-arg=-Wl,--no-insert-timestamp')
    } else {
        $flags += @('-C','link-arg=/DEPENDENTLOADFLAG:0x800','-C','link-arg=/Brepro')
    }
    foreach ($prefixPath in @($HOME, $env:CARGO_HOME, $env:RUSTUP_HOME, $metadata.target_directory, $PWD.Path)) {
        if ($prefixPath) { $flags += "--remap-path-prefix=$prefixPath=/build" }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $null = [IO.Directory]::CreateDirectory($probe)
    $null = [IO.Directory]::CreateDirectory((Join-Path $root 'notices'))
    if ($Trial) { Build-Images @('MyWorkDiagnostics','load-worker') }

    $sdk = & dotnet --version
    if ($LASTEXITCODE -or $sdk -ne '10.0.405') { throw 'Требуется .NET SDK 10.0.405 на компьютере сборки.' }
    $project = 'sensors/ProbeHost.csproj'
    & dotnet restore $project --locked-mode --source $env:NUGET_PACKAGES -p:NuGetAudit=false
    if ($LASTEXITCODE) { throw 'Не удалось восстановить пакеты .NET по файлу блокировки.' }
    & dotnet publish $project --no-restore -c Release -r win-x64 --self-contained true -o $probe -warnaserror `
        -p:EnableBenchCpuProbe=false -p:DebugType=None -p:DebugSymbols=false -p:Deterministic=true
    if ($LASTEXITCODE) { throw 'Не удалось собрать автономный сборщик.' }
    Assert-FileList $probe (Get-ProbeFiles)
    Write-Notices $root $Target $metadata
    if ($Trial) {
        [IO.File]::Copy((Join-Path $PSScriptRoot 'notices/TRIAL.txt'), (Join-Path $root 'TRIAL.txt'))
    } else {
        Sign-Image (Join-Path $probe 'ProbeHost.exe')
        $env:MWDIAG_PUBLISHER_SHA256 = $PublisherSha256.ToLowerInvariant()
        $env:MWDIAG_PROBE_SHA256 = Get-ListHash $probe (Get-ProbeFiles)
        Build-Images @('load-worker','probe-bootstrap')
        Assert-NativeImage $bootstrap -Bootstrap
        Assert-NativeImage $worker -Restricted
        Sign-Image $worker
        Sign-Image $bootstrap
        $env:MWDIAG_BOOTSTRAP_SHA256 = (Get-FileHash -LiteralPath $bootstrap).Hash.ToLowerInvariant()
        $env:MWDIAG_WORKER_SHA256 = (Get-FileHash -LiteralPath $worker).Hash.ToLowerInvariant()
        $env:MWDIAG_LAYOUT_SHA256 = Get-LayoutPin $root
        Build-Images @('MyWorkDiagnostics')
        Assert-NativeImage $gui -Restricted -Layout $env:MWDIAG_LAYOUT_SHA256
        Sign-Image $gui
    }
    [IO.File]::WriteAllText((Join-Path $root 'SHA256SUMS'), (Get-Checksums $root (Get-Layout -Trial:$Trial)))
    Assert-Package $root -Trial:$Trial -PublisherSha256 $PublisherSha256
    Write-Package $root $archive -Trial:$Trial
    & (Join-Path $PSScriptRoot 'check.ps1') -Archive $archive -Trial:$Trial -PublisherSha256 $PublisherSha256
    $null = [IO.Directory]::CreateDirectory($destination)
    [IO.File]::Move($archive, $result)
    "Архив сохранён в $result"
} finally {
    foreach ($name in $previous.Keys) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
    Pop-Location
    [IO.Directory]::Delete($work, $true)
}
