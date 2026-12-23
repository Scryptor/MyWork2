using ProbeHost;
using System.Buffers.Binary;
using System.Text;
using System.Text.Json.Nodes;
using Xunit;

namespace ProbeHost.Tests;

public sealed class InventoryTests
{
    [Fact]
    public void ProtectionOffIsDistinctFromUnknownOrUnreported()
    {
        Assert.False(Inventory.ProtectionState(0u));
        Assert.True(Inventory.ProtectionState(1u));
        Assert.Null(Inventory.ProtectionState(2u));
        Assert.Null(Inventory.ProtectionState(null));
        Assert.Null(Inventory.ProtectionState("1"));
    }

    private static readonly Guid Session = new("b7a4decd-6a64-4904-8481-3a4b9f4f3d9b");

    private static byte[] Frame(int seq, string command, string suffix = "")
    {
        byte[] body = Encoding.UTF8.GetBytes($$"""{"version":1,"session":"{{Session}}","seq":{{seq}},"command":"{{command}}"{{suffix}}}""");
        byte[] header = new byte[4];
        BinaryPrimitives.WriteInt32LittleEndian(header, body.Length);
        return [.. header, .. body];
    }

    private sealed class Duplex(params byte[][] data) : MemoryStream(data.SelectMany(a => a).ToArray())
    {
        private readonly MemoryStream _responses = new();
        public override ValueTask WriteAsync(ReadOnlyMemory<byte> buffer, CancellationToken token = default) =>
            _responses.WriteAsync(buffer, token);
        public IEnumerable<JsonNode> Responses()
        {
            _responses.Position = 0;
            while (_responses.Position < _responses.Length)
            {
                var len = new byte[4];
                _responses.ReadExactly(len);
                int n = BinaryPrimitives.ReadInt32LittleEndian(len);
                Assert.InRange(n, 1, 262144);
                var data = new byte[n];
                _responses.ReadExactly(data);
                yield return JsonNode.Parse(data)!;
            }
        }
        protected override void Dispose(bool disposing)
        {
            if (disposing) _responses.Dispose();
            base.Dispose(disposing);
        }
    }

    private sealed class Blocked(Func<double?> capture) : IProbe
    {
        public string Metric => "cpu_mean_frequency";
        public TaskCompletionSource Disposed { get; } = new(TaskCreationOptions.RunContinuationsAsynchronously);
        public Observation Capture() => Observation.Display(Metric, capture());
        public void Dispose() => Disposed.TrySetResult();
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task CancellationDuringCaptureDefersDispose(bool inventory)
    {
        using var release = new ManualResetEventSlim();
        using var cancellation = new CancellationTokenSource(TimeSpan.FromSeconds(10));
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        bool Wait()
        {
            entered.SetResult();
            if (!release.Wait(TimeSpan.FromSeconds(8))) throw new TimeoutException();
            return true;
        }
        var source = new Blocked(() => Wait() ? 2000 : 0);
        using var duplex = new Duplex(Frame(1, "capabilities"), Frame(2, "read", inventory ? ",\"page\":0" : ""));
        var service = new Collector([source], _ => Wait()).ServeAsync(duplex, Session, cancellation.Token);
        try
        {
            await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
            await cancellation.CancelAsync();
            await Assert.ThrowsAnyAsync<OperationCanceledException>(() => service);
            Assert.False(source.Disposed.Task.IsCompleted);
        }
        finally { release.Set(); }
        await source.Disposed.Task.WaitAsync(TimeSpan.FromSeconds(5));
    }

    [Fact]
    public async Task ProtectedPagesAreFixedTypedAndIndependentOfSensorRead()
    {
        var source = new Blocked(() => 1800);
        using var stream = new Duplex(Frame(1, "capabilities"), Frame(2, "read", ",\"page\":0"),
            Frame(3, "read", ",\"page\":1"), Frame(4, "read", ",\"page\":2"), Frame(5, "read"), Frame(6, "stop"));
        var collector = new Collector([source], key => key switch
        {
            ProtectedField.SecureBoot => true,
            ProtectedField.Tpm => false,
            ProtectedField.DiskProtection => throw new UnauthorizedAccessException("private-demo"),
            _ => throw new InvalidOperationException()
        });
        await collector.ServeAsync(stream, Session, default);
        var frames = stream.Responses().ToArray();
        Assert.Equal(6, frames.Length);
        Assert.Null(frames[0]["page"]);
        for (int page = 0; page < 3; page++)
        {
            var frame = frames[page + 1];
            Assert.Equal(page, frame["page"]!.GetValue<int>());
            Assert.Equal(page < 2, frame["more"]!.GetValue<bool>());
            Assert.Equal("read", frame["command"]!.ToString());
            Assert.Null(frame["readings"]);
            Assert.DoesNotContain("private-demo", frame.ToJsonString());
        }
        Assert.Equal("secure_boot", frames[1]["key"]!.ToString());
        Assert.True(frames[1]["value"]!.GetValue<bool>());
        Assert.Equal("tpm", frames[2]["key"]!.ToString());
        Assert.False(frames[2]["value"]!.GetValue<bool>());
        Assert.Equal("disk_protection", frames[3]["key"]!.ToString());
        Assert.Equal("denied", frames[3]["status"]!.ToString());
        Assert.Null(frames[3]["value"]);
        Assert.Equal("cpu_mean_frequency", frames[4]["readings"]![0]!["metric"]!.ToString());
        Assert.True(source.Disposed.Task.IsCompleted);
    }

    [Theory]
    [InlineData("read", ",\"page\":3")]
    [InlineData("read", ",\"page\":1")]
    [InlineData("read", ",\"page\":-1")]
    [InlineData("read", ",\"page\":0,\"path\":\"demo\"")]
    [InlineData("read", ",\"page\":0,\"query\":\"SELECT\"")]
    [InlineData("read", ",\"page\":0,\"page\":0")]
    [InlineData("stop", ",\"page\":0")]
    public async Task RejectsArbitraryOrOutOfSequencePages(string command, string suffix)
    {
        using var stream = new Duplex(Frame(1, "capabilities"), Frame(2, command, suffix));
        var service = new Collector([], _ => true).ServeAsync(stream, Session, default);
        await Assert.ThrowsAsync<InvalidDataException>(() => service);
        Assert.Single(stream.Responses());
    }

    [Fact]
    public async Task MissingProtectedProviderIsNotADisabledSetting()
    {
        using var stream = new Duplex(Frame(1, "capabilities"), Frame(2, "read", ",\"page\":0"));
        await new Collector([]).ServeAsync(stream, Session, default);
        var page = stream.Responses().Last();
        Assert.Equal("denied", page["status"]!.ToString());
        Assert.Null(page["value"]);
    }

    [Fact]
    public async Task DiskListHasOnlySessionKeysAndDisplayProperties()
    {
        using var stream = new Duplex(Frame(1,"capabilities"), Frame(2,"disk_list"), Frame(3,"stop"));
        var lab = new DiskReadTests.Lab();
        await new Collector([], null, new DiskRead(lab)).ServeAsync(stream, Session, default);
        var frames = stream.Responses().ToArray();
        Assert.Equal(3, frames.Length);
        var item = Assert.Single(frames[1]["targets"]!.AsArray())!;
        Assert.Equal(4, Guid.Parse(item["id"]!.ToString()).Version);
        Assert.Equal("DEMO123", item["serial"]!.ToString());
        Assert.Equal(5, item.AsObject().Count);
        Assert.Equal(0, lab.Opens);
    }

    [Theory]
    [InlineData("read", ",\"disk\":null")]
    [InlineData("disk_begin", ",\"disk\":7")]
    [InlineData("disk_begin", ",\"disk\":\"not-an-id\"")]
    [InlineData("disk_list", ",\"path\":\"DEMO\"")]
    [InlineData("disk_list", ",\"page\":0")]
    [InlineData("disk_list", ",\"disk\":null")]
    [InlineData("disk_begin", ",\"disk\":\"71e7b997-3257-4040-811d-a64eb78653dc\",\"offset\":0")]
    [InlineData("disk_begin", ",\"disk\":\"71e7b997-3257-4040-811d-a64eb78653dc\"")]
    public async Task DiskOperationsRejectPathsOffsetsAndUnissuedValues(string command, string suffix)
    {
        using var stream = new Duplex(Frame(1, "capabilities"), Frame(2, command, suffix));
        var lab = new DiskReadTests.Lab();
        var service = new Collector([], null, new DiskRead(lab)).ServeAsync(stream, Session, default);
        await Assert.ThrowsAsync<InvalidDataException>(() => service);
        Assert.Single(stream.Responses());
        Assert.Equal(0, lab.Opens);
    }
}
