param(
    [Parameter(Mandatory = $true)]
    [string] $Folder,
    [switch] $IncludeWorkfiles
)

$ErrorActionPreference = 'Stop'
[xml] $config = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'MyWork.xml') -Raw -Encoding UTF8
foreach ($item in $config.service.env) {
    if ($item.name -in @('MW_DATA_DIR', 'MW_DATABASE_URL', 'PGPASSFILE')) {
        Set-Item -LiteralPath ('Env:' + $item.name) -Value $item.value
    }
}
$service = Get-Service -Name $config.service.id
if ($service.Status -ne 'Running') {
    throw 'Сервер MyWork не запущен'
}
if (!(Test-Path -LiteralPath $Folder -PathType Container)) {
    throw 'Укажите существующую папку для копий'
}
try {
    Stop-Service -InputObject $service
    $options = @()
    if ($IncludeWorkfiles) {
        $options += '--include-workfiles'
    }
    & (Join-Path $PSScriptRoot 'mw-server.exe') pg-backup $Folder @options
    if ($LASTEXITCODE -ne 0) {
        throw 'Копия MyWork не создана или в ней не хватает файлов. Причина указана выше'
    }
}
finally {
    Start-Service -InputObject $service
}
