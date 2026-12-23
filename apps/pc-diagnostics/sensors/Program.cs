using System.Diagnostics;
using System.Globalization;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Principal;
using Microsoft.Win32.SafeHandles;

namespace ProbeHost;

internal readonly record struct Launch(Guid Session, int OwnerPid)
{
    internal static bool TryParse(string[] args, out Launch launch)
    {
        launch = default;
        if (args.Length != 2 || !Guid.TryParseExact(args[0], "D", out var session) || session.Version != 4 ||
            !int.TryParse(args[1], NumberStyles.None, CultureInfo.InvariantCulture, out var owner) || owner <= 0)
            return false;
        launch = new(session, owner);
        return true;
    }

    internal bool AllowsPeer(uint pid, uint serverSession, int ownSession, bool elevated, string? image, bool inherited = false)
    {
        if (pid != OwnerPid || serverSession != ownSession) return false;
        if (!elevated) return true;
        // Полный путь подписанного окна и процесс уже сверил загрузчик
        // до наследования канала. Здесь повторно сверяем его владельца.
        return inherited && image != null && Path.IsPathFullyQualified(image) &&
            string.Equals(Path.GetFileName(image), "MyWorkDiagnostics.exe", StringComparison.Ordinal);
    }

    // Время старта CLR не входит в срок ответа на команду capabilities.
    internal static ValueTask SignalReadyAsync(Stream stream, bool inherited) =>
        inherited ? stream.WriteAsync("MWR1"u8.ToArray()) : ValueTask.CompletedTask;

    internal static bool Channel(string? raw, string directory, string? windows, bool inJob, out nint value)
    {
        value = 0;
        if (!inJob || string.IsNullOrEmpty(windows) || !Path.IsPathFullyQualified(directory)) return false;
        string probe = Path.TrimEndingDirectorySeparator(directory);
        const string prefix = "MyWorkDiagnostics-";
        return Path.GetFileName(probe) == "probe" &&
            Path.GetDirectoryName(probe) is string root &&
            string.Equals(Path.GetDirectoryName(root), windows, StringComparison.OrdinalIgnoreCase) &&
            Path.GetFileName(root) is string name && name.StartsWith(prefix, StringComparison.Ordinal) &&
            Guid.TryParseExact(name[prefix.Length..], "N", out var id) && id.Version == 4 &&
            nint.TryParse(raw, NumberStyles.None, CultureInfo.InvariantCulture, out value) && value > 0;
    }
}

internal static class Program
{
    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint pid);

    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeServerSessionId(SafePipeHandle pipe, out uint id);

    [DllImport("kernel32.dll")]
    private static extern bool IsProcessInJob(nint process, nint job, out bool inJob);

    [DllImport("kernel32.dll")]
    private static extern bool GetHandleInformation(nint handle, out uint flags);

    [DllImport("kernel32.dll")]
    private static extern bool SetHandleInformation(nint handle, uint mask, uint flags);

    private static async Task<int> Main(string[] args)
    {
        if (!OperatingSystem.IsWindows() || !Launch.TryParse(args, out var launch)) return 2;
        try
        {
            using var self = Process.GetCurrentProcess();
            using var owner = Process.GetProcessById(launch.OwnerPid);
            using var identity = WindowsIdentity.GetCurrent();
            bool elevated = new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
            nint channel = 0;
            if (elevated && (!IsProcessInJob(self.Handle, 0, out bool inJob) ||
                !Launch.Channel(Environment.GetEnvironmentVariable("MWDIAG_PIPE"), AppContext.BaseDirectory,
                    Path.GetDirectoryName(Environment.SystemDirectory), inJob, out channel) ||
                !GetHandleInformation(channel, out var flags) || (flags & 1) == 0 ||
                !SetHandleInformation(channel, 1, 0))) return 3;
            // После UAC не открываем новое соединение по имени. Загрузчик
            // передал только проверенный дескриптор с уровнем Identification.
            using var pipe = elevated
                ? new NamedPipeClientStream(PipeDirection.InOut, true, true, new SafePipeHandle(channel, true))
                : new NamedPipeClientStream(".", $"MyWorkDiagnostics-{launch.Session:N}",
                    PipeDirection.InOut, PipeOptions.Asynchronous, TokenImpersonationLevel.Identification);
            if (!elevated) await pipe.ConnectAsync(5000);
            string? image = elevated ? owner.MainModule?.FileName : null;
            if (!GetNamedPipeServerProcessId(pipe.SafePipeHandle, out uint pid) ||
                !GetNamedPipeServerSessionId(pipe.SafePipeHandle, out uint session) ||
                !launch.AllowsPeer(pid, session, self.SessionId, elevated, image, channel != 0) ||
                owner.HasExited)
                return 3;

            // Все источники открываются лениво при первом read.
            var collector = new Collector([new CpuFrequency(), new CpuTemperature(elevated)],
                elevated ? Inventory.ReadWindows : null, elevated ? new DiskRead(new WindowsDiskSource(image!)) : null);
            await Launch.SignalReadyAsync(pipe, channel != 0);
            await collector.ServeAsync(pipe, launch.Session, CancellationToken.None);
            return 0;
        }
        catch (Exception)
        {
            // Отказ закрывает единственное соединение. Не печатаем пути и сведения об учётной записи.
            return 1;
        }
    }
}
