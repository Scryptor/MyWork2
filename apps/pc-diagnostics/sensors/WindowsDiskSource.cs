using Microsoft.Win32.SafeHandles;
using System.Buffers.Binary;
using System.Management;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;

namespace ProbeHost;

internal static class DiskFields
{
    internal static string[] ProgramImages(string original, string? staged)
    {
        if (!Path.IsPathFullyQualified(original) || staged == null || !Path.IsPathFullyQualified(staged))
            throw new InvalidDataException();
        return [original, staged];
    }

    internal static uint UInt(byte[] data, int index) =>
        BinaryPrimitives.ReadUInt32LittleEndian(data.AsSpan(index, 4));

    internal static string? Serial(byte[] data)
    {
        if (data.Length < 40 || UInt(data, 0) < 36 || UInt(data, 0) > UInt(data, 4) || UInt(data, 4) > data.Length ||
            UInt(data, 28) != 17 || UInt(data, 24) is < 36 or > 4096) return null;
        int offset = (int)UInt(data, 24);
        if (offset >= UInt(data, 4)) return null;
        int end = Array.IndexOf(data, (byte)0, offset);
        if (end < 0 || end >= UInt(data, 4) || end - offset is < 1 or > 128) return null;
        for (int i = offset; i < end; i++)
            if (data[i] is < 32 or > 126) return null;
        return Encoding.ASCII.GetString(data, offset, end - offset).Trim();
    }

    internal static bool? Healthy(byte[] data)
    {
        // STORAGE_PROTOCOL_DATA_DESCRIPTOR и глобальная страница NVMe SMART / Health.
        if (data.Length < 560 || UInt(data, 0) != 48 || UInt(data, 4) != 48 ||
            UInt(data, 8) != 3 || UInt(data, 12) != 2 || UInt(data, 24) < 40 ||
            UInt(data, 28) != 512 || UInt(data, 24) > data.Length - 520) return null;
        var page = data.AsSpan(8 + (int)UInt(data, 24), 512);
        if (page[3] > 100 || page[4] is 0 or > 100) return null;
        return page[0] == 0 && page[3] >= page[4] && page[5] < 100 &&
            !page.Slice(160, 16).ContainsAnyExcept((byte)0);
    }

    internal static uint[] Extents(byte[] data)
    {
        if (data.Length < 8 || UInt(data, 0) is 0 or > 256 || 8 + 24 * UInt(data, 0) > data.Length)
            throw new InvalidDataException();
        var result = new uint[UInt(data, 0)];
        for (int i = 0; i < result.Length; i++)
        {
            result[i] = UInt(data, 8 + i * 24);
            long offset = BinaryPrimitives.ReadInt64LittleEndian(data.AsSpan(16 + i * 24, 8));
            long length = BinaryPrimitives.ReadInt64LittleEndian(data.AsSpan(24 + i * 24, 8));
            if (offset < 0 || length <= 0 || offset > long.MaxValue - length)
                throw new InvalidDataException();
        }
        return result;
    }
}

[SupportedOSPlatform("windows")]
internal sealed class WindowsDiskSource(string ownerImage) : IDiskSource
{
    private const uint QueryProperty = 0x2d1400, Number = 0x2d1080, Length = 0x7405c, Extents = 0x560000;

    public DiskIdentity[] Discover(CancellationToken cancellation)
    {
        var media = ProgramMedia(cancellation);
        var rows = Inventory(media, cancellation);
        return rows.Select(row =>
        {
            cancellation.ThrowIfCancellationRequested();
            if (row.Healthy != true || row.Program) return row;
            try
            {
                // На этапе выбора нет доступа к содержимому диска.
                using var handle = Physical(row.Number, false);
                return Inspect(handle, row, false, cancellation);
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                return row with { Healthy = null };
            }
        }).ToArray();
    }

    public IDiskReader Open(uint number, CancellationToken cancellation)
    {
        cancellation.ThrowIfCancellationRequested();
        var rows = Inventory(ProgramMedia(cancellation), cancellation);
        var row = rows.Single(r => r.Number == number);
        if (row.Program || row.Healthy != true || DiskRead.SerialKey(row.Serial) is not string key ||
            rows.Count(r => DiskRead.SerialKey(r.Serial) == key) != 1)
            throw new InvalidDataException();
        cancellation.ThrowIfCancellationRequested();
        var handle = Physical(number, true);
        try
        {
            // До первого блока повторно получить серийный номер, размер, номер
            // диска и SMART именно с дескриптора, которым будем читать.
            return new Reader(handle, Inspect(handle, row, true, cancellation));
        }
        catch
        {
            handle.Dispose();
            throw;
        }
    }

    private static DiskIdentity[] Inventory(HashSet<uint> media, CancellationToken token)
    {
        using var search = new ManagementObjectSearcher(@"root\Microsoft\Windows\Storage",
            "SELECT Number, SerialNumber, Size, BusType, HealthStatus, IsOffline FROM MSFT_Disk");
        search.Options.Timeout = TimeSpan.FromSeconds(1);
        using var items = search.Get();
        var result = new List<DiskIdentity>();
        foreach (ManagementObject item in items)
        {
            using (item)
            {
                token.ThrowIfCancellationRequested();
                if (result.Count >= 256 || item["Number"] is not uint n) throw new InvalidDataException();
                string serial = (item["SerialNumber"] as string)?.Trim() ?? "";
                bool? health = item["BusType"] is ushort or uint && Convert.ToUInt32(item["BusType"]) == 17 &&
                    item["IsOffline"] is false && item["HealthStatus"] is ushort or uint
                    ? Convert.ToUInt32(item["HealthStatus"]) == 0 : null;
                result.Add(new(n, serial, item["Size"] is ulong bytes ? bytes : 0, health, media.Contains(n)));
            }
        }
        return result.ToArray();
    }

    private static DiskIdentity Inspect(SafeFileHandle handle, DiskIdentity row, bool read, CancellationToken token)
    {
        var number = Query(handle, Number, [], 12, token);
        if (number.Length != 12 || DiskFields.UInt(number, 0) != 7 || DiskFields.UInt(number, 4) != row.Number ||
            DiskFields.UInt(number, 8) != 0) return row with { Healthy = null };
        if (read && BinaryPrimitives.ReadUInt64LittleEndian(Query(handle, Length, [], 8, token)) != row.Capacity)
            return row with { Healthy = null };
        string? actual = DiskFields.Serial(Query(handle, QueryProperty, new byte[12], 4096, token));
        if (string.IsNullOrWhiteSpace(actual) || actual != row.Serial) return row with { Healthy = null };
        var request = new byte[560];
        request[0] = 49;
        request[8] = 3;
        request[12] = request[16] = 2;
        request[24] = 40;
        request[29] = 2;
        return row with { Healthy = DiskFields.Healthy(Query(handle, QueryProperty, request, 560, token)) };
    }

    private HashSet<uint> ProgramMedia(CancellationToken token)
    {
        var media = new HashSet<uint>();
        // Окно остаётся на исходном носителе, сборщик работает из защищённой копии.
        var paths = DiskFields.ProgramImages(ownerImage, Environment.ProcessPath);
        foreach (string path in paths)
        {
            var root = new StringBuilder(32768);
            var volume = new StringBuilder(128);
            if (string.IsNullOrWhiteSpace(path) || !GetVolumePathNameW(path, root, root.Capacity) ||
                !GetVolumeNameForVolumeMountPointW(root.ToString(), volume, volume.Capacity) ||
                !volume.ToString().StartsWith(@"\\?\Volume{", StringComparison.Ordinal))
                throw new InvalidDataException();
            using var handle = OpenHandle(volume.ToString().TrimEnd('\\'), false);
            media.UnionWith(DiskFields.Extents(Query(handle, Extents, [], 8 + 256 * 24, token)));
        }
        return media;
    }

    private static SafeFileHandle Physical(uint number, bool read) => OpenHandle(
        FormattableString.Invariant($@"\\.\PhysicalDrive{number}"), read);

    private static SafeFileHandle OpenHandle(string name, bool read)
    {
        const uint GenericRead = 0x80000000, ShareReadWrite = 3, OpenExisting = 3, Overlapped = 0x40000000;
        var handle = CreateFileW(name, read ? GenericRead : 0, ShareReadWrite, 0, OpenExisting, Overlapped, 0);
        if (!handle.IsInvalid) return handle;
        int error = Marshal.GetLastPInvokeError();
        handle.Dispose();
        if (error == 5) throw new UnauthorizedAccessException();
        throw new IOException();
    }

    private sealed class Reader(SafeFileHandle handle, DiskIdentity identity) : IDiskReader
    {
        public DiskIdentity Identity => identity;
        public int Read(long offset, int size, CancellationToken cancellation)
        {
            // Канал возвращает только длину. Содержимое даже не копируется в
            // управляемую память. Буфер и смещение выровнены и для секторов 4 КиБ.
            if (size != 262144 || offset is < 0 or > 16777216 - 262144 || offset % size != 0)
                throw new InvalidDataException();
            nint raw = Marshal.AllocHGlobal(size + 65535);
            try
            {
                nint aligned = (raw + 65535) & ~(nint)65535;
                return Transfer(handle, 0, [], aligned, size, offset, cancellation);
            }
            finally { Marshal.FreeHGlobal(raw); }
        }
        public void Dispose() => handle.Dispose();
    }

    private static byte[] Query(SafeFileHandle file, uint code, byte[] request, int capacity, CancellationToken token)
    {
        nint output = Marshal.AllocHGlobal(capacity);
        try
        {
            int n = Transfer(file, code, request, output, capacity, 0, token);
            byte[] data = new byte[n];
            Marshal.Copy(output, data, 0, n);
            return data;
        }
        finally { Marshal.FreeHGlobal(output); }
    }

    private static int Transfer(SafeFileHandle file, uint code, byte[] request,
        nint buffer, int capacity, long offset, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        using var signal = new ManualResetEvent(false);
        var state = new Operation { Offset = offset, Event = signal.SafeWaitHandle.DangerousGetHandle() };
        nint op = Marshal.AllocHGlobal(Marshal.SizeOf<Operation>());
        var pinned = GCHandle.Alloc(request, GCHandleType.Pinned);
        try
        {
            Marshal.StructureToPtr(state, op, false);
            using var registration = token.Register(() => CancelIoEx(file, op));
            token.ThrowIfCancellationRequested();
            bool ok = code == 0 ? ReadFile(file, buffer, capacity, 0, op)
                : DeviceIoControl(file, code, pinned.AddrOfPinnedObject(), request.Length, buffer, capacity, 0, op);
            if (!ok && Marshal.GetLastPInvokeError() != 997) throw new IOException();
            // Даже после запроса отмены буферы и OVERLAPPED принадлежат
            // выполняющемуся вызову до подтверждения GetOverlappedResult.
            if (token.IsCancellationRequested) CancelIoEx(file, op);
            if (!GetOverlappedResult(file, op, out int bytes, true))
            {
                token.ThrowIfCancellationRequested();
                throw new IOException();
            }
            if (bytes < 0 || bytes > capacity) throw new InvalidDataException();
            return bytes;
        }
        finally
        {
            pinned.Free();
            Marshal.FreeHGlobal(op);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct Operation
    {
        public nint Internal, InternalHigh;
        public long Offset;
        public nint Event;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    private static extern SafeFileHandle CreateFileW(string path, uint access, uint share, nint security,
        uint disposition, uint flags, nint template);
    [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
    private static extern bool GetVolumePathNameW(string path, StringBuilder root, int capacity);
    [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
    private static extern bool GetVolumeNameForVolumeMountPointW(string root, StringBuilder volume, int capacity);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ReadFile(SafeFileHandle file, nint output, int size, nint done, nint op);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool DeviceIoControl(SafeFileHandle file, uint code, nint input, int length,
        nint output, int capacity, nint done, nint op);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetOverlappedResult(SafeFileHandle file, nint op, out int bytes, bool wait);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CancelIoEx(SafeFileHandle file, nint op);
}
