using Microsoft.Win32;
using System.Management;
using System.Runtime.Versioning;

namespace ProbeHost;

internal enum ProtectedField : uint { SecureBoot, Tpm, DiskProtection }

internal sealed record InventoryPage(uint Version, Guid Session, ulong Seq, string Command, uint Page,
    bool More, string Key, bool? Value, string Status);

internal static class Inventory
{
    internal const uint Pages = 3;

    // Один типизированный результат на страницу. Никаких имён компьютеров,
    // строк WMI, путей и дополнительных полей со стороны клиента.
    internal static InventoryPage Capture(Guid session, ulong seq, uint page, Func<ProtectedField, bool?>? source)
    {
        string key = (ProtectedField)page switch
        {
            ProtectedField.SecureBoot => "secure_boot",
            ProtectedField.Tpm => "tpm",
            ProtectedField.DiskProtection => "disk_protection",
            _ => throw new InvalidDataException()
        };
        InventoryPage Result(bool? value, string status) =>
            new(1, session, seq, "read", page, page + 1 < Pages, key, value, status);

        if (source == null) return Result(null, "denied");
        try
        {
            bool? value = source((ProtectedField)page);
            return Result(value, value.HasValue ? "known" : "absent");
        }
        catch (UnauthorizedAccessException) { return Result(null, "denied"); }
        catch (System.Security.SecurityException) { return Result(null, "denied"); }
        catch (TimeoutException) { return Result(null, "timeout"); }
        catch (PlatformNotSupportedException) { return Result(null, "unsupported"); }
        catch (Exception ex) when (ex is not OperationCanceledException)
        {
            return Result(null, "error");
        }
    }

    [SupportedOSPlatform("windows")]
    internal static bool? ReadWindows(ProtectedField field)
    {
        try
        {
            return field switch
            {
                ProtectedField.SecureBoot => SecureBoot(),
                ProtectedField.Tpm => Tpm(),
                ProtectedField.DiskProtection => DiskProtection(),
                _ => throw new InvalidDataException()
            };
        }
        catch (ManagementException ex)
        {
            throw ex.ErrorCode switch
            {
                ManagementStatus.AccessDenied => new UnauthorizedAccessException(),
                ManagementStatus.InvalidClass or ManagementStatus.InvalidNamespace => new PlatformNotSupportedException(),
                ManagementStatus.Timedout => new TimeoutException(),
                _ => new InvalidDataException()
            };
        }
    }

    [SupportedOSPlatform("windows")]
    private static bool? SecureBoot()
    {
        using var key = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\SecureBoot\State", false);
        return key?.GetValue("UEFISecureBootEnabled") switch { 0 => false, 1 => true, _ => null };
    }

    [SupportedOSPlatform("windows")]
    private static bool? Tpm()
    {
        using var query = new ManagementObjectSearcher(@"root\CIMV2\Security\MicrosoftTpm",
            "SELECT IsEnabled_InitialValue FROM Win32_Tpm");
        query.Options.Timeout = TimeSpan.FromSeconds(1);
        using var items = query.Get();
        foreach (ManagementObject item in items)
        {
            using (item) return item["IsEnabled_InitialValue"] as bool?;
        }
        return null;
    }

    [SupportedOSPlatform("windows")]
    private static bool? DiskProtection()
    {
        using var query = new ManagementObjectSearcher(@"root\CIMV2\Security\MicrosoftVolumeEncryption",
            "SELECT ProtectionStatus FROM Win32_EncryptableVolume WHERE VolumeType = 0");
        query.Scope.Options.Authentication = AuthenticationLevel.PacketPrivacy;
        query.Options.Timeout = TimeSpan.FromSeconds(1);
        using var items = query.Get();
        bool seen = false;
        bool? result = null;
        foreach (ManagementObject item in items)
        {
            using (item)
            {
                if (seen) throw new InvalidDataException();
                seen = true;
                result = ProtectionState(item["ProtectionStatus"]);
            }
        }
        return result;
    }

    internal static bool? ProtectionState(object? value) =>
        value switch { 0u => false, 1u => true, _ => null };
}
