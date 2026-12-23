using System.Buffers.Binary;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace ProbeHost;

internal sealed record Observation(string Metric, double? Value, string Status, ulong? SampleId = null, ulong? AgeMs = null)
{
    internal static Observation Display(string metric, double? value) => value switch
    {
        null => new(metric, null, "absent"),
        double number when double.IsFinite(number) => new(metric, number, "display_only"),
        _ => new(metric, null, "error")
    };
}

internal interface IProbe : IDisposable
{
    string Metric { get; }
    Observation Capture();
}

internal sealed class Collector(IProbe[] sources, Func<ProtectedField, bool?>? inventory = null, DiskRead? disks = null) : IDisposable
{
    private const int MaxFrame = 256 * 1024;
    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        UnmappedMemberHandling = JsonUnmappedMemberHandling.Disallow,
        AllowDuplicateProperties = false,
        RespectRequiredConstructorParameters = true,
        MaxDepth = 6
    };

    private sealed record Request(uint Version, Guid Session, ulong Seq, string Command, JsonElement Page = default, JsonElement Disk = default);
    private sealed record ListReply(uint Version, Guid Session, ulong Seq, string Command, DiskChoice[] Targets);
    private sealed record DiskReply(uint Version, Guid Session, ulong Seq, string Command, DiskResult Result);
    private sealed record Response(uint Version, Guid Session, ulong Seq, string Command, Observation[] Readings);

    internal Observation[] Read(CancellationToken cancellation)
    {
        var readings = new List<Observation>(sources.Length);
        foreach (var source in sources)
        {
            cancellation.ThrowIfCancellationRequested();
            try
            {
                readings.Add(source.Capture());
            }
            catch (UnauthorizedAccessException)
            {
                readings.Add(new(source.Metric, null, "denied"));
            }
            catch (Exception ex) when (ex is not OperationCanceledException)
            {
                // Не передаём имена, пути и текст ошибок из Windows или библиотеки.
                readings.Add(new(source.Metric, null, "error"));
            }
        }
        return readings.ToArray();
    }

    private static Request Parse(byte[] bytes, Guid session, ulong next)
    {
        Request? request;
        try
        {
            request = JsonSerializer.Deserialize<Request>(bytes, Json);
        }
        catch (JsonException)
        {
            throw new InvalidDataException();
        }
        if (request is not { Version: 1 } || request.Session != session || request.Seq != next ||
            (next == 1 ? request.Command != "capabilities" : request.Command is not ("read" or "stop" or "disk_list" or "disk_begin" or "disk_progress" or "disk_cancel")))
            throw new InvalidDataException();
        bool takesId = request.Command is "disk_begin" or "disk_progress" or "disk_cancel";
        if (takesId ? request.Disk.ValueKind != JsonValueKind.String : request.Disk.ValueKind != JsonValueKind.Undefined)
            throw new InvalidDataException();
        return request;
    }

    internal async Task ServeAsync(Stream stream, Guid session, CancellationToken cancellation)
    {
        Task? pending = null;
        uint nextPage = 0;
        try
        {
            var header = new byte[4];
            ulong next = 1;
            // Ждём первую команду или EOF без чтения оборудования. После первого байта
            // срок один на весь кадр, опрос и отправку ответа.
            while (await stream.ReadAsync(header.AsMemory(0, 1), cancellation) != 0)
            {
                using var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
                deadline.CancelAfter(TimeSpan.FromSeconds(2));
                var token = deadline.Token;
                await stream.ReadExactlyAsync(header.AsMemory(1), token);
                int size = BinaryPrimitives.ReadInt32LittleEndian(header);
                if (size is <= 0 or > MaxFrame) throw new InvalidDataException();
                var input = new byte[size];
                await stream.ReadExactlyAsync(input, token);
                var request = Parse(input, session, next);
                byte[] output;
                if (request.Command.StartsWith("disk_", StringComparison.Ordinal))
                {
                    if (disks == null || nextPage != 0 || request.Page.ValueKind != JsonValueKind.Undefined)
                        throw new InvalidDataException();
                    if (request.Command == "disk_list")
                    {
                        var capture = Task.Run(() => disks.List(token), token);
                        pending = capture;
                        var rows = await capture.WaitAsync(token);
                        pending = null;
                        output = JsonSerializer.SerializeToUtf8Bytes(new ListReply(1, session, next, request.Command, rows), Json);
                    }
                    else
                    {
                        if (!request.Disk.TryGetGuid(out var id) || id.Version != 4) throw new InvalidDataException();
                        var result = request.Command switch
                        {
                            "disk_begin" => disks.Begin(id),
                            "disk_progress" => disks.Progress(id),
                            "disk_cancel" => disks.Cancel(id),
                            _ => throw new InvalidDataException()
                        };
                        output = JsonSerializer.SerializeToUtf8Bytes(new DiskReply(1, session, next, request.Command, result), Json);
                    }
                }
                else if (request.Page.ValueKind != JsonValueKind.Undefined)
                {
                    if (request.Command != "read" || request.Page.ValueKind != JsonValueKind.Number ||
                        !request.Page.TryGetUInt32(out uint page) || page != nextPage || page >= Inventory.Pages)
                        throw new InvalidDataException();
                    var capture = Task.Run(() => Inventory.Capture(session, request.Seq, page, inventory), token);
                    pending = capture;
                    var reply = await capture.WaitAsync(token);
                    pending = null;
                    nextPage = reply.More ? page + 1 : 0;
                    output = JsonSerializer.SerializeToUtf8Bytes(reply, Json);
                }
                else
                {
                    Observation[] readings = [];
                    if (request.Command == "read")
                    {
                        if (nextPage != 0) throw new InvalidDataException();
                        var capture = Task.Run(() => Read(token), token);
                        pending = capture;
                        readings = await capture.WaitAsync(token);
                        pending = null;
                    }
                    var response = new Response(1, session, next, request.Command, readings);
                    output = JsonSerializer.SerializeToUtf8Bytes(response, Json);
                }
                next = checked(next + 1);
                if (output.Length > MaxFrame) throw new InvalidDataException();
                BinaryPrimitives.WriteInt32LittleEndian(header, output.Length);
                await stream.WriteAsync(header, token);
                await stream.WriteAsync(output, token);
                if (request.Command == "stop") return;
            }
        }
        finally
        {
            // Отмена не должна вызывать Close одновременно с зависшим драйвером.
            // Отдельный процесс может выйти, не дожидаясь фонового потока.
            if (pending is { IsCompleted: false })
                _ = pending.ContinueWith(_ => Dispose(), TaskScheduler.Default);
            else
                Dispose();
        }
    }

    public void Dispose()
    {
        disks?.Dispose();
        foreach (var source in sources) source.Dispose();
    }
}
