# Статическая проверка структуры PE32+. Файлы комплекта не загружаются в процесс.
function Get-ImageOffset([byte[]] $Bytes, [int] $Sections, [int] $Count, [long] $Rva, [int] $Size) {
    for ($i = 0; $i -lt $Count; $i++) {
        $base = $Sections + 40 * $i
        $distance = $Rva - [BitConverter]::ToUInt32($Bytes, $base + 12)
        $raw = [long][BitConverter]::ToUInt32($Bytes, $base + 20) + $distance
        if ($distance -ge 0 -and $distance + $Size -le [BitConverter]::ToUInt32($Bytes, $base + 16) -and
            $raw -gt 0 -and $raw + $Size -le $Bytes.Length) { return [int]$raw }
    }
    throw 'Комплект содержит неверную ссылку внутри PE.'
}

function Assert-PortableBytes([byte[]] $Bytes, [switch] $TrialEntry) {
    $text = [Text.Encoding]::ASCII.GetString($Bytes)
    if ($TrialEntry -and $text.Contains("r$([char]0)u$([char]0)n$([char]0)a$([char]0)s$([char]0)")) {
        throw 'Комплект для испытаний не должен содержать вызов runas.'
    }
    if ($text -match 'BenchCpu|/Users/|/private/tmp/|/home/|[A-Z]:[\\/]Users[\\/]') {
        throw 'Комплект содержит стендовый код или путь компьютера сборки.'
    }
}

function Assert-NativeImage([string] $Path, [switch] $Bootstrap, [switch] $Restricted, [string] $Layout, [switch] $TrialEntry) {
    $data = [IO.File]::ReadAllBytes($Path)
    Assert-PortableBytes $data -TrialEntry:$TrialEntry
    if ($data.Length -lt 256 -or [BitConverter]::ToUInt16($data, 0) -ne 0x5a4d) { throw 'Комплект содержит файл без MZ.' }
    $pe = [long][BitConverter]::ToUInt32($data, 60)
    if ($pe + 264 -gt $data.Length -or [BitConverter]::ToUInt32($data, $pe) -ne 0x4550 -or
        [BitConverter]::ToUInt16($data, $pe + 4) -ne 0x8664 -or [BitConverter]::ToUInt16($data, $pe + 24) -ne 0x20b -or
        [BitConverter]::ToUInt16($data, $pe + 20) -ne 240 -or [BitConverter]::ToUInt32($data, $pe + 132) -ne 16) {
        throw 'Комплект рассчитан на Windows x64.'
    }
    $sections = $pe + 264
    $count = [BitConverter]::ToUInt16($data, $pe + 6)
    if ($count -lt 1 -or $count -gt 96 -or $sections + $count * 40 -gt $data.Length) { throw 'Комплект содержит некорректный PE.' }
    $directories = $pe + 136
    $imports = Get-ImageOffset $data $sections $count ([BitConverter]::ToUInt32($data, $directories + 8)) 20
    # Встроенный загрузчик не использует альтернативный или отложенный импорт.
    if (($Restricted -or $Bootstrap) -and [BitConverter]::ToUInt64($data, $directories + 104) -ne 0) {
        throw 'Комплект содержит отложенный импорт.'
    }
    $system = @('kernel32','kernelbase','ntdll','advapi32','user32','bcrypt','bcryptprimitives','secur32',
        'ws2_32','iphlpapi','ole32','oleaut32','combase','comdlg32','pdh','setupapi','gdi32',
        'dxgi','d3d11','powrprof','cfgmgr32','wevtapi','wlanapi','shell32','ucrtbase','crypt32','userenv')
    if ($Bootstrap) { $system = @('kernel32','kernelbase','ntdll','advapi32','bcrypt','bcryptprimitives','user32','ws2_32') }
    for ($i = 0; ; $i++) {
        if ($i -gt 128 -or $imports + 20 -gt $data.Length) { throw 'Комплект содержит неверный импорт.' }
        $rva = [BitConverter]::ToUInt32($data, $imports + 12)
        if ($rva -eq 0) { break }
        $start = Get-ImageOffset $data $sections $count $rva 1
        $end = [Array]::IndexOf($data, [byte]0, $start)
        if ($end -le $start -or $end -gt $start + 128) { throw 'Комплект содержит неверное имя DLL.' }
        $dll = [Text.Encoding]::ASCII.GetString($data, $start, $end - $start)
        if ($dll -notmatch '\Aapi-ms-win-(core|crt)-[0-9a-z-]+\.dll\z' -and
            ($dll -notmatch '\A([0-9a-z_]+)\.dll\z' -or $Matches[1] -notin $system)) {
            throw "Комплект требует постороннюю библиотеку $dll."
        }
        $imports += 20
    }
    if ($i -eq 0) { throw 'Комплект не содержит таблицу импорта.' }
    if ($Bootstrap -or $Restricted) {
        $config = Get-ImageOffset $data $sections $count ([BitConverter]::ToUInt32($data, $directories + 80)) 80
        if ([BitConverter]::ToUInt32($data, $directories + 84) -lt 80 -or
            [BitConverter]::ToUInt32($data, $config) -lt 80 -or [BitConverter]::ToUInt16($data, $config + 78) -ne 0x800) {
            throw 'Комплект не ограничивает загрузку библиотек системной папкой.'
        }
    }
    if ($Layout) {
        # Только подписанное содержимое секции данных. Вне образа есть исключённые
        # из Authenticode байты, в частности сама таблица сертификатов.
        for ($i = 0; $i -lt $count; $i++) {
            $offset = $sections + 40 * $i
            if ([Text.Encoding]::ASCII.GetString($data, $offset, 8).TrimEnd([char]0) -cne '.rdata') { continue }
            $raw = [BitConverter]::ToUInt32($data, $offset + 20)
            $length = [BitConverter]::ToUInt32($data, $offset + 16)
            if ([Text.Encoding]::ASCII.GetString($data, $raw, $length).Contains($Layout)) { return }
        }
        throw 'Комплект не соответствует данным подписанного окна.'
    }
}

function Assert-Publisher([string] $Path, [string] $PublisherSha256) {
    if (!$IsWindows -or $PublisherSha256 -notmatch '\A[0-9a-f]{64}\z') {
        throw 'Комплект выпуска проверяется на Windows с известным SHA-256 издателя.'
    }
    try { $signature = Get-AuthenticodeSignature -LiteralPath $Path -ErrorAction Stop }
    catch { throw 'Комплект не прошёл проверку подписи.' }
    if ($signature.Status -ne 'Valid' -or $signature.SignatureType -ne 'Authenticode' -or
        $signature.SignerCertificate.GetCertHashString('SHA256') -ne $PublisherSha256) {
        throw 'Комплект содержит неподтверждённую подпись или другого издателя.'
    }
}
