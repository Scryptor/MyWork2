using ProbeHost;
using Xunit;

namespace ProbeHost.Tests;

public sealed class DiskReadTests
{
    private static readonly DiskIdentity Good = new(7, "DEMO123", 33554432, true, false);

    internal sealed class Lab : IDiskSource, IDiskReader
    {
        public DiskIdentity Identity { get; set; } = Good;
        public DiskIdentity[] List { get; set; } = [Good];
        public int Opens, Reads, Closed;
        public Func<long, int, int>? ReadPage;
        public DiskIdentity[] Discover(CancellationToken cancellation) => List;
        public IDiskReader Open(uint number, CancellationToken cancellation)
        {
            Assert.Equal(7u, number);
            Opens++;
            return this;
        }
        public int Read(long offset, int size, CancellationToken cancellation)
        {
            Assert.True(offset >= 0 && offset + size <= 16777216);
            Reads++;
            return ReadPage?.Invoke(offset, size) ?? size;
        }
        public void Dispose() => Closed++;
    }

    private static async Task<DiskResult> Result(DiskRead disk, Guid id)
    {
        using var cancel = new CancellationTokenSource(5000);
        DiskResult result;
        while ((result = disk.Progress(id)).Code == "running")
            await Task.Delay(1, cancel.Token);
        return result;
    }

    [Fact]
    public async Task OnlyAnIssuedIdCanReadAndNothingAfterTheSixteenMegabyteLimit()
    {
        var lab = new Lab();
        using var disk = new DiskRead(lab);
        var stale = Assert.Single(disk.List(default)).Id;
        var id = Assert.Single(disk.List(default)).Id;
        Assert.NotEqual(stale, id);
        Assert.Throws<InvalidDataException>(() => disk.Begin(stale));
        Assert.Throws<InvalidDataException>(() => disk.Begin(Guid.NewGuid()));
        Assert.Equal(0, lab.Opens);
        disk.Begin(id);
        var result = await Result(disk, id);
        Assert.Equal("complete", result.Code);
        Assert.Equal(16777216, result.Bytes);
        Assert.InRange(result.DurationMs, 0, 5000);
        Assert.Equal(1, lab.Opens);
        Assert.Equal(1, lab.Closed);
        Assert.Throws<InvalidDataException>(() => disk.Begin(id));
        Assert.Throws<InvalidDataException>(() => disk.Progress(stale));
        disk.List(default);
        Assert.Throws<InvalidDataException>(() => disk.Progress(id));
    }

    [Fact]
    public async Task TheSameHandleMustStillIdentifyTheSameHealthyPhysicalDevice()
    {
        foreach (var target in new[] {
            Good with { Healthy = false }, Good with { Healthy = null }, Good with { Program = true },
            Good with { Serial = "CHANGED" }, Good with { Number = 4 }, Good with { Capacity = Good.Capacity + 100 },
        })
        {
            var lab = new Lab { Identity = target };
            using var disk = new DiskRead(lab);
            var id = Assert.Single(disk.List(default)).Id;
            disk.Begin(id);
            Assert.Equal("changed", (await Result(disk, id)).Code);
            Assert.Equal(0, lab.Reads);
        }
    }

    [Fact]
    public void UnknownHealthCriticalFlagsAndProgramMediaCannotBeSelected()
    {
        foreach (var target in new[] {
            Good with { Healthy = false }, Good with { Healthy = null }, Good with { Program = true },
            Good with { Serial = "" }, Good with { Capacity = 4096 },
        })
        {
            var lab = new Lab { List = [target] };
            using var disk = new DiskRead(lab);
            var id = Assert.Single(disk.List(default)).Id;
            Assert.Throws<InvalidDataException>(() => disk.Begin(id));
            Assert.Equal(0, lab.Opens);
        }
        foreach (var duplicate in new[] { Good with { Number = 4 }, Good with { Serial = "OTHER" } })
        {
            var lab = new Lab { List = [Good, duplicate] };
            using var disk = new DiskRead(lab);
            var id = disk.List(default).First().Id;
            Assert.Throws<InvalidDataException>(() => disk.Begin(id));
            Assert.Equal(0, lab.Opens);
        }
    }

    [Theory]
    [InlineData(" 0000-0000 ")]
    [InlineData("FFFF FFFF")]
    [InlineData(" UNKNOWN ")]
    [InlineData("n/a")]
    [InlineData("To be filled by O.E.M.")]
    [InlineData(" . / ")]
    [InlineData("Default String")]
    [InlineData("Serial Number")]
    public void PlaceholderCannotIdentifyADrive(string serial)
    {
        var lab = new Lab { List = [Good with { Serial = serial }] };
        using var disk = new DiskRead(lab);
        var row = Assert.Single(disk.List(default));
        Assert.Throws<InvalidDataException>(() => disk.Begin(row.Id));
        Assert.Equal(0, lab.Opens);
    }

    [Fact]
    public async Task StopOnFirstShortOrFailedReadAndReportOnlyActualBytes()
    {
        foreach (bool fail in new[] { true, false })
        {
            var lab = new Lab { ReadPage = (offset, size) => offset == 0 ? size :
                fail ? throw new IOException("private") : 4096 };
            using var disk = new DiskRead(lab);
            var id = Assert.Single(disk.List(default)).Id;
            disk.Begin(id);
            var result = await Result(disk, id);
            Assert.Equal("error", result.Code);
            Assert.Equal(2, lab.Reads);
            Assert.Equal(262144 + (fail ? 0 : 4096), result.Bytes);
            Assert.Equal(1, lab.Closed);
        }
    }

    [Fact]
    public async Task LosingAccessAfterTheFirstBlockPreservesProgress()
    {
        var lab = new Lab { ReadPage = (offset, size) => offset == 0 ? size : throw new UnauthorizedAccessException() };
        using var disk = new DiskRead(lab);
        var id = Assert.Single(disk.List(default)).Id;
        disk.Begin(id);
        var result = await Result(disk, id);
        Assert.Equal("error", result.Code);
        Assert.Equal(262144, result.Bytes);
        Assert.Equal(2, lab.Reads);
    }

    [Fact]
    public async Task ExpiredBudgetStopsBeforeAnotherRead()
    {
        long now = 0;
        var lab = new Lab { ReadPage = (_, size) => { now += 5000; return size; } };
        using var disk = new DiskRead(lab, () => now);
        var id = Assert.Single(disk.List(default)).Id;
        disk.Begin(id);
        var result = await Result(disk, id);
        Assert.Equal("timeout", result.Code);
        Assert.Equal(262144, result.Bytes);
        Assert.Equal(5000, result.DurationMs);
        Assert.Equal(1, lab.Reads);
    }

    [Fact]
    public async Task RequestedCancellationIsNotYetAcknowledgement()
    {
        using var release = new ManualResetEventSlim();
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var lab = new Lab { ReadPage = (_, size) => {
            entered.SetResult();
            if (!release.Wait(TimeSpan.FromSeconds(5))) throw new TimeoutException();
            return size;
        }};
        using var disk = new DiskRead(lab);
        var id = Assert.Single(disk.List(default)).Id;
        disk.Begin(id);
        try {
            await entered.Task.WaitAsync(TimeSpan.FromSeconds(3));
            disk.Cancel(id);
            Assert.Equal("running", disk.Progress(id).Code);
            Assert.Throws<InvalidDataException>(() => disk.List(default));
            Assert.Equal(0, lab.Closed);
        } finally { release.Set(); }
        var result = await Result(disk, id);
        Assert.Equal("cancelled", result.Code);
        Assert.Equal(1, lab.Reads);
        Assert.Equal(1, lab.Closed);
    }

    [Fact]
    public void NvmeHealthAndVolumeExtentsFailClosedOnMalformedOrDangerousData()
    {
        var data = new byte[560];
        data[0] = data[4] = 48;
        data[8] = 3;
        data[12] = 2;
        data[24] = 40;
        data[29] = 2;
        data[51] = 100;
        data[52] = 10;
        Assert.True(DiskFields.Healthy(data));
        foreach (int i in new[] { 48, 208, 223 })
        {
            data[i] = 1;
            Assert.False(DiskFields.Healthy(data));
            data[i] = 0;
        }
        data[53] = 100;
        Assert.False(DiskFields.Healthy(data));
        data[53] = 0;
        data[51] = 5;
        Assert.False(DiskFields.Healthy(data));
        Assert.Null(DiskFields.Healthy(data[..559]));
        data[24] = 32;
        Assert.Null(DiskFields.Healthy(data));

        var volume = new byte[56];
        volume[0] = 2;
        volume[8] = 4;
        volume[32] = 9;
        volume[24] = volume[48] = 128;
        Assert.Equal(new uint[] { 4, 9 }, DiskFields.Extents(volume));
        Assert.Throws<InvalidDataException>(() => DiskFields.Extents(volume[..55]));
        volume[47] = 0x80;
        Assert.Throws<InvalidDataException>(() => DiskFields.Extents(volume));
        BitConverter.GetBytes(long.MaxValue).CopyTo(volume, 40);
        Assert.Throws<InvalidDataException>(() => DiskFields.Extents(volume));
        volume[0] = 0;
        Assert.Throws<InvalidDataException>(() => DiskFields.Extents(volume));
    }

    [Fact]
    public void SerialMustComeFromAnIntactNvmeDescriptor()
    {
        var data = new byte[60];
        data[0] = 40;
        data[4] = 60;
        data[24] = 40;
        data[28] = 17;
        " SYNTH-7 "u8.CopyTo(data.AsSpan(40));
        Assert.Equal("SYNTH-7", DiskFields.Serial(data));
        data[0] = 255;
        Assert.Null(DiskFields.Serial(data));
        data[0] = 40;
        data[28] = 7;
        Assert.Null(DiskFields.Serial(data));
        data[28] = 17;
        data[24] = 4;
        Assert.Null(DiskFields.Serial(data));
        data[24] = 40;
        Array.Fill(data, (byte)'A', 40, 20);
        Assert.Null(DiskFields.Serial(data));
    }
}
