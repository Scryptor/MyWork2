using System.Diagnostics;

namespace ProbeHost;

internal sealed record DiskIdentity(uint Number, string Serial, ulong Capacity, bool? Healthy, bool Program);
internal sealed record DiskChoice(Guid Id, uint Number, string Serial, bool? Healthy, bool Program);
internal sealed record DiskResult(Guid Id, string Code, long Bytes, long DurationMs);

internal interface IDiskSource
{
    DiskIdentity[] Discover(CancellationToken cancellation);
    IDiskReader Open(uint number, CancellationToken cancellation);
}

internal interface IDiskReader : IDisposable
{
    DiskIdentity Identity { get; }
    int Read(long offset, int size, CancellationToken cancellation);
}

// Объект принадлежит одному сеансу. На каждый список выпускаются новые
// одноразовые ключи. Посылать номер диска, путь или размер чтения нельзя.
internal sealed class DiskRead(IDiskSource source, Func<long>? clock = null) : IDisposable
{
    private const int Limit = 16 * 1024 * 1024, Block = 256 * 1024, Budget = 5000;
    private readonly Dictionary<Guid, DiskIdentity> _issued = [];
    private readonly Func<long> _now = clock ?? (() => Stopwatch.GetElapsedTime(0).Ticks / TimeSpan.TicksPerMillisecond);
    private CancellationTokenSource? _stop;
    private Task<DiskResult>? _worker;
    private Guid _id;
    private long _start, _bytes;
    private int _cancelled;

    internal static string? SerialKey(string serial)
    {
        if (serial.Length > 128 || !serial.All(c => c >= ' ' && c <= '~')) return null;
        string key = new string(serial.Where(char.IsAsciiLetterOrDigit).ToArray()).ToUpperInvariant();
        return key is "" or "UNKNOWN" or "NA" or "NONE" or "NULL" or "TOBEFILLEDBYOEM" or
            "DEFAULTSTRING" or "SERIALNUMBER" or "NOTSPECIFIED" or "NOTAVAILABLE" ||
            key.All(c => c == '0') || key.All(c => c == 'F') ? null : key;
    }

    internal DiskChoice[] List(CancellationToken cancellation)
    {
        if (_worker is { IsCompleted: false }) throw new InvalidDataException();
        _worker = null;
        _issued.Clear();
        var rows = source.Discover(cancellation);
        if (rows.Length > 256) throw new InvalidDataException();
        var result = new List<DiskChoice>();
        foreach (var row in rows)
        {
            cancellation.ThrowIfCancellationRequested();
            var id = Guid.NewGuid();
            bool usable = SerialKey(row.Serial) is string key && row.Capacity >= Limit &&
                rows.Count(r => r.Number == row.Number || SerialKey(r.Serial) == key) == 1;
            if (usable && row.Healthy == true && !row.Program) _issued.Add(id, row);
            result.Add(new(id, row.Number, usable ? row.Serial : "", usable ? row.Healthy : null, row.Program));
        }
        return result.ToArray();
    }

    internal DiskResult Begin(Guid id)
    {
        if (_worker is { IsCompleted: false } || !_issued.TryGetValue(id, out var identity))
            throw new InvalidDataException();
        _issued.Clear();
        _stop?.Dispose();
        _stop = new CancellationTokenSource(Budget);
        _id = id;
        _bytes = _cancelled = 0;
        _start = _now();
        _worker = Task.Run(() => Run(identity, _stop.Token));
        return Progress(id);
    }

    internal DiskResult Progress(Guid id)
    {
        if (_worker == null || _id != id) throw new InvalidDataException();
        return _worker.IsCompleted ? _worker.GetAwaiter().GetResult() : Current("running");
    }

    internal DiskResult Cancel(Guid id)
    {
        if (_worker == null || _id != id) throw new InvalidDataException();
        Interlocked.Exchange(ref _cancelled, 1);
        _stop?.Cancel();
        return Progress(id);
    }

    private DiskResult Current(string code) =>
        new(_id, code, Interlocked.Read(ref _bytes), Math.Max(0, _now() - _start));

    private DiskResult Run(DiskIdentity selected, CancellationToken token)
    {
        string Stopped() => Volatile.Read(ref _cancelled) != 0 ? "cancelled" : "timeout";
        bool Expired() => token.IsCancellationRequested || _now() - _start >= Budget;
        try
        {
            if (Expired()) return Current(Stopped());
            using var disk = source.Open(selected.Number, token);
            if (disk.Identity != selected) return Current("changed");
            while (_bytes < Limit)
            {
                if (Expired()) return Current(Stopped());
                int bytes = disk.Read(_bytes, Block, token);
                if (bytes < 0 || bytes > Block) return Current("error");
                Interlocked.Add(ref _bytes, bytes);
                if (Expired()) return Current(Stopped());
                if (bytes != Block) return Current("error");
            }
            var done = Current("complete");
            return done.DurationMs >= Budget ? done with { Code = "timeout" } : done;
        }
        catch (UnauthorizedAccessException) { return Current(_bytes == 0 ? "denied" : "error"); }
        catch (OperationCanceledException) { return Current(Stopped()); }
        catch (TimeoutException) { return Current("timeout"); }
        catch (Exception) { return Current(Expired() ? Stopped() : "error"); }
    }

    public void Dispose()
    {
        if (_stop == null) return;
        _stop.Cancel();
        var cancellation = _stop;
        if (_worker is { IsCompleted: false })
            _ = _worker.ContinueWith(_ => cancellation.Dispose(), TaskScheduler.Default);
        else cancellation.Dispose();
    }
}
