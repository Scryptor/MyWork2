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

    internal bool AllowsPeer(uint pid, uint serverSession, int ownSession, bool elevated, string? image)
    {
        if (pid != OwnerPid || serverSession != ownSession) return false;
        if (!elevated) return true;
        string expected = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "..", "MyWorkDiagnostics.exe"));
        return string.Equals(expected, image, StringComparison.OrdinalIgnoreCase);
    }
}

internal static class Program
{
    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint pid);

    [DllImport("kernel32.dll")]
    private static extern bool GetNamedPipeServerSessionId(SafePipeHandle pipe, out uint id);

    private static async Task<int> Main(string[] args)
    {
        if (!OperatingSystem.IsWindows() || !Launch.TryParse(args, out var launch)) return 2;
        try
        {
            using var self = Process.GetCurrentProcess();
            using var owner = Process.GetProcessById(launch.OwnerPid);
            using var identity = WindowsIdentity.GetCurrent();
            bool elevated = new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
            // Окно не должно получать право действовать с учётной записью сборщика.
            using var pipe = new NamedPipeClientStream(".", $"MyWorkDiagnostics-{launch.Session:N}",
                PipeDirection.InOut, PipeOptions.Asynchronous, TokenImpersonationLevel.Identification);
            await pipe.ConnectAsync(5000);
            if (!GetNamedPipeServerProcessId(pipe.SafePipeHandle, out uint pid) ||
                !GetNamedPipeServerSessionId(pipe.SafePipeHandle, out uint session) ||
                !launch.AllowsPeer(pid, session, self.SessionId, elevated, elevated ? owner.MainModule?.FileName : null) ||
                owner.HasExited)
                return 3;

            // Все источники открываются лениво при первом read.
            var collector = new Collector([new CpuFrequency(), new CpuTemperature(elevated)],
                elevated ? Inventory.ReadWindows : null, elevated ? new DiskRead(new WindowsDiskSource()) : null);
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
