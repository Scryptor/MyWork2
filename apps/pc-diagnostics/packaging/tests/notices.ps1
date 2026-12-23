#requires -Version 7.4
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path (Split-Path $PSScriptRoot) 'notices.ps1')
$dir = [IO.Directory]::CreateTempSubdirectory('mwdiag-notice-').FullName
try {
    [IO.File]::WriteAllText((Join-Path $dir 'sample.nuspec'), @'
<package><metadata><id>Sample</id><version>9.9.9</version>
<license type="expression">LicenseRef-Example</license>
<repository type="git" url="https://example.invalid/sample" commit="abc" /></metadata></package>
'@)
    $log = @(Get-NuGetNotice 'Sample' '9.9.9' $dir 3>&1)
    if ($log.Count -ne 2 -or $log[0] -isnot [Management.Automation.WarningRecord] -or
        $log[1].Summary -notlike '*Sample 9.9.9*LicenseRef-Example*https://example.invalid/sample/tree/abc*' -or
        $log[1].Summary -notlike '*Проверьте*') { throw 'Пропущено уведомление о новом компоненте.' }
    $rust = @(Get-ComponentNotice 'Sample v9.9.9' 'LicenseRef-Example' 'https://example.invalid' $dir 3>&1)
    if ($rust.Count -ne 2 -or $rust[1].Summary -notlike '*Sample v9.9.9*https://example.invalid*Проверьте*') {
        throw 'Нет примечания о компоненте Rust без текста лицензии.'
    }
    [IO.File]::WriteAllText((Join-Path $dir 'LICENSE.txt'), 'Условия учебного пакета.')
    $notice = Get-NuGetNotice 'Sample' '9.9.9' $dir
    if ($notice.Files.Count -ne 1 -or $notice.Files[0].Name -cne 'LICENSE.txt') { throw 'Не найден текст условий.' }
    'Уведомления для нового компонента и пакета без текста проверены.'
} finally { [IO.Directory]::Delete($dir, $true) }

$trial = [IO.File]::ReadAllText((Join-Path (Split-Path $PSScriptRoot) 'notices/TRIAL.txt'))
foreach ($word in @('без повышения прав', '.NET', 'Сеть', 'Отправить в MyWork', 'квитанц', 'флешк', 'SHA-256')) {
    if (!$trial.Contains($word)) { throw "Нет инструкции для мастера «$word»." }
}
if ($trial -match 'пока недоступна') { throw 'Памятка не учитывает сетевую передачу отчёта.' }
