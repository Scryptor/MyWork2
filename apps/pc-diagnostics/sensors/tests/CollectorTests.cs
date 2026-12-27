using System.Buffers.Binary;
using System.IO.Pipes;
using System.Text;
using System.Text.Json.Nodes;
using ProbeHost;
using Xunit;

namespace ProbeHost.Tests;

public sealed class CollectorTests
{
    private sealed class Source(Func<double?> read) : IProbe
    {
        public bool Closed { get; private set; }
        public string Metric => "cpu_mean_frequency";
        public Observation Capture() => Observation.Display(Metric, read());
        public void Dispose() => Closed = true;
    }

    [Fact]
    public void MissingValueIsNotAStoppedFan()
    {
        var missing = Observation.Display("fan", null);
        var stopped = Observation.Display("fan", 0);
        Assert.Null(missing.Value);
        Assert.Equal("absent", missing.Status);
        Assert.Equal(0d, stopped.Value);
        Assert.Equal("display_only", stopped.Status);
        Assert.Null(stopped.AgeMs);
        Assert.Null(stopped.SampleId);
    }

    [Fact]
    public void ReadFailuresDoNotLeakOrHideTheOtherSource()
    {
        using var collector = new Collector([
            new Source(() => throw new IOException("demo-private-value")),
            new Source(() => 1800)
        ]);
        var readings = collector.Read(default);
        Assert.Equal(new[]
        {
            new Observation("cpu_mean_frequency", null, "error"),
            new Observation("cpu_mean_frequency", 1800d, "display_only")
        }, readings);
    }

    [Fact]
    public async Task CancellationClosesSource()
    {
        var source = new Source(() => 1700);
        using var cancellation = new CancellationTokenSource();
        cancellation.Cancel();
        await Assert.ThrowsAnyAsync<OperationCanceledException>(() =>
            new Collector([source]).ServeAsync(Stream.Null, Guid.NewGuid(), cancellation.Token));
        Assert.True(source.Closed);
    }

    private static readonly Guid Session = new("b7a4decd-6a64-4904-8481-3a4b9f4f3d9b");

    [Fact]
    public async Task ReadinessAndStopDoNotAccessHardware()
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        var token = deadline.Token;
        string name = $"probe-test-{Guid.NewGuid():N}";
        using var server = new NamedPipeServerStream(name, PipeDirection.InOut, 1, PipeTransmissionMode.Byte,
            PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);
        using var client = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous);
        await Task.WhenAll(server.WaitForConnectionAsync(token), client.ConnectAsync(token));
        int calls = 0;
        var source = new Source(() => { calls++; return 1800; });
        var serving = new Collector([source]).ServeAsync(client, Session, token);
        var fixture = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "probe-session.json")))!.AsArray();
        foreach (var item in fixture)
        {
            var request = item!["request"]!;
            await server.WriteAsync(Frame(request.ToJsonString()), token);
            byte[] header = new byte[4];
            await server.ReadExactlyAsync(header, token);
            int size = BinaryPrimitives.ReadInt32LittleEndian(header);
            Assert.InRange(size, 1, 262144);
            byte[] body = new byte[size];
            await server.ReadExactlyAsync(body, token);
            Assert.True(JsonNode.DeepEquals(item["response"], JsonNode.Parse(body)));
            Assert.Equal(request["command"]!.ToString() == "capabilities" ? 0 : 1, calls);
        }
        await serving;
        Assert.True(source.Closed);
    }

    private static byte[] Frame(string json)
    {
        byte[] body = Encoding.UTF8.GetBytes(json);
        var header = new byte[4];
        BinaryPrimitives.WriteInt32LittleEndian(header, body.Length);
        return [.. header, .. body];
    }

    [Theory]
    [InlineData("read", 1, 1, "")]
    [InlineData("run", 1, 1, "")]
    [InlineData("capabilities", 2, 1, "")]
    [InlineData("capabilities", 1, 2, "")]
    [InlineData("capabilities", 1, 1, ",\"path\":\"demo\"")]
    [InlineData("capabilities", 1, 1, ",\"seq\":1")]
    public async Task RejectsUnknownUnorderedAndExtraCommands(string command, int version, int seq, string extra)
    {
        string json = $$"""{"version":{{version}},"session":"{{Session}}","seq":{{seq}},"command":"{{command}}"{{extra}}}""";
        await InvalidAsync(Frame(json));
    }

    [Fact]
    public async Task RejectsWrongSessionAndInvalidLengths()
    {
        await InvalidAsync(Frame($$"""{"version":1,"session":"{{Guid.NewGuid()}}","seq":1,"command":"capabilities"}"""));
        await InvalidAsync([0, 0, 0, 0]);
        await InvalidAsync([1, 0, 4, 0]);
    }

    private static async Task InvalidAsync(byte[] frame)
    {
        var source = new Source(() => 1800);
        using var stream = new MemoryStream(frame);
        await Assert.ThrowsAsync<InvalidDataException>(() =>
            new Collector([source]).ServeAsync(stream, Session, default));
        Assert.True(source.Closed);
    }

    [Fact]
    public async Task DisconnectClosesSource()
    {
        var source = new Source(() => 1800);
        await new Collector([source]).ServeAsync(Stream.Null, Session, default);
        Assert.True(source.Closed);
    }

    [Theory]
    [InlineData(double.NaN)]
    [InlineData(double.NegativeInfinity)]
    public void NonFiniteResultsBecomeUnavailable(double value)
    {
        var sample = Observation.Display("cpu_mean_frequency", value);
        Assert.Null(sample.Value);
        Assert.Equal("error", sample.Status);
    }

    [Fact]
    public void OwnerMustMatchProcessAndSession()
    {
        Assert.True(Launch.TryParse([Session.ToString(), "4242"], out var start));
        string path = Path.GetFullPath(Path.Combine(AppContext.BaseDirectory, "..", "..", "MyWorkDiagnostics.exe"));
        Assert.False(start.AllowsPeer(4242, 4, 4, true, path));
        Assert.True(start.AllowsPeer(4242, 4, 4, true, path, true));
        Assert.False(start.AllowsPeer(2333, 4, 4, true, path, true));
        Assert.False(start.AllowsPeer(4242, 3, 4, true, path, true));
        Assert.False(start.AllowsPeer(4242, 4, 4, true, "any.exe", true));
        Assert.True(start.AllowsPeer(4242, 4, 4, false, null));
        Assert.False(Launch.TryParse([Session.ToString(), "0"], out _));
        Assert.False(Launch.TryParse([Guid.Empty.ToString(), "4242"], out _));
        Assert.False(Launch.TryParse([Session.ToString(), "4242", "--read"], out _));
    }

    [Fact]
    public void ElevatedProbeNeedsAnInheritedChannelInAnIsolatedJob()
    {
        string windows = Path.GetFullPath("Windows");
        string trusted = Path.Combine(windows, $"MyWorkDiagnostics-{Session:N}", "probe");
        Assert.True(Launch.Channel("328", trusted, windows, true, out var value));
        Assert.Equal(328, value);
        Assert.False(Launch.Channel("328", trusted, windows, false, out _));
        foreach (string? id in new[] { null, "", "0", "-1", "328 read", "+33" })
            Assert.False(Launch.Channel(id, trusted, windows, true, out _));
        foreach (string dir in new[] { "probe", Path.Combine(windows, "Temp", "probe"),
            Path.Combine(windows, "MyWorkDiagnostics-demo", "probe"),
            Path.Combine(windows, "Temp", $"MyWorkDiagnostics-{Session:N}", "probe") })
            Assert.False(Launch.Channel("328", dir, windows, true, out _));
    }

    [Fact]
    public void DiskReadExcludesBothOriginalAndStagedProgramMedia()
    {
        string original = Path.GetFullPath(Path.Combine("USB", "MyWorkDiagnostics.exe"));
        string staged = Path.GetFullPath(Path.Combine("Windows", "probe", "ProbeHost.exe"));
        Assert.Equal([original, staged], DiskFields.ProgramImages(original, staged));
        Assert.Throws<InvalidDataException>(() => DiskFields.ProgramImages("", staged));
        Assert.Throws<InvalidDataException>(() => DiskFields.ProgramImages(original, "relative.exe"));
    }

    [Fact]
    public async Task OnlyTheInheritedChannelAnnouncesRuntimeReadiness()
    {
        using var wire = new MemoryStream();
        await Launch.SignalReadyAsync(wire, false);
        Assert.Empty(wire.ToArray());
        await Launch.SignalReadyAsync(wire, true);
        Assert.Equal("MWR1"u8.ToArray(), wire.ToArray());
    }

    [Fact]
    public void IncompleteCpuSetDoesNotProducePartialMean()
    {
        Assert.Equal(1350d, CpuFrequency.FromClocks([1500, 1200]).Value);
        Assert.Null(CpuFrequency.FromClocks([1500, 0]).Value);
        Assert.Null(CpuFrequency.FromClocks([]).Value);
    }

#if PROBE_BENCH_CPU
    [Fact]
    public void BenchProbeRequiresElevationBeforeAccessingHardware()
    {
        using var temperature = new CpuTemperature(false);
        Assert.Equal("denied", temperature.Capture().Status);
    }
#else
    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void DefaultBuildRejectsUnverifiedSourceRegardlessOfPrivileges(bool elevated)
    {
        using var temperature = new CpuTemperature(elevated);
        var reading = temperature.Capture();
        Assert.Null(reading.Value);
        Assert.Equal("unverified", reading.Status);
    }
#endif

    [Fact]
    public void CpuThermalDistanceIsNotTemperature()
    {
        var intel = CpuTemperature.Select([("CPU Package", 56), ("Distance to TjMax", 40)]);
        Assert.Equal("package_temperature", intel.Metric);
        Assert.Equal(56d, intel.Value);
        Assert.Equal("display_only", intel.Status);
        Assert.Equal("tdie_temperature", CpuTemperature.Select([("Core (Tdie)", 74)]).Metric);
        Assert.Equal("tctl_tdie_temperature", CpuTemperature.Select([("Core (Tctl/Tdie)", 70)]).Metric);
        Assert.Null(CpuTemperature.Select([("CPU Package", 54), ("CPU Package", 72)]).Value);
        Assert.Null(CpuTemperature.Select([("Core (Tctl)", 60), ("Core Average", 52)]).Value);
    }
}
