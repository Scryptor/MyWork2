using System.Runtime.InteropServices;
#if PROBE_BENCH_CPU
using LibreHardwareMonitor.Hardware;
using LibreHardwareMonitor.PawnIo;
#endif

namespace ProbeHost;

internal sealed class CpuFrequency : IProbe
{
    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessorPower
    {
        public uint Number, MaxMhz, CurrentMhz, MhzLimit, MaxIdleState, CurrentIdleState;
    }

    [DllImport("kernel32.dll")]
    private static extern uint GetActiveProcessorCount(ushort group);

    [DllImport("powrprof.dll")]
    private static extern uint CallNtPowerInformation(int level, IntPtr input, uint inputSize,
        [Out] ProcessorPower[] output, uint outputSize);

    private const string Name = "cpu_mean_frequency";
    public string Metric => Name;

    internal static Observation FromClocks(uint[] clocks) =>
        Observation.Display(Name, clocks.Length == 0 || clocks.Contains(0u) ? null : clocks.Average(n => (double)n));

    public Observation Capture()
    {
        // CurrentMhz — оценка Windows с учётом текущего ограничения частоты.
        const int ProcessorInformation = 11;
        uint count = GetActiveProcessorCount(ushort.MaxValue);
        if (count is 0 or > 64) return new(Name, null, "unsupported");
        var processors = new ProcessorPower[count];
        uint size = count * (uint)Marshal.SizeOf<ProcessorPower>();
        uint result = CallNtPowerInformation(ProcessorInformation, IntPtr.Zero, 0, processors, size);
        return result switch
        {
            0 => FromClocks(processors.Select(p => p.CurrentMhz).ToArray()),
            0xC0000022 => new(Name, null, "denied"),
            _ => new(Name, null, "error")
        };
    }

    public void Dispose() { }
}

internal sealed class CpuTemperature(bool elevated) : IProbe
{
    private const string Name = "cpu_temperature";
    public string Metric => Name;

    internal static Observation Select(IEnumerable<(string Name, double? Value)> sensors)
    {
        Observation? temperature = null;
        foreach (var (name, value) in sensors)
        {
            string? metric = name switch
            {
                "CPU Package" => "package_temperature",
                "Core (Tdie)" => "tdie_temperature",
                "Core (Tctl/Tdie)" => "tctl_tdie_temperature",
                _ => null
            };
            if (metric == null) continue;
            if (temperature != null) return new(Name, null, "ambiguous");
            temperature = Observation.Display(metric, value);
        }
        return temperature ?? new(Name, null, "absent");
    }

    public Observation Capture()
    {
#if PROBE_BENCH_CPU
        if (!elevated) return new(Name, null, "denied");
        return (_probe ??= new BenchCpu()).Capture();
#else
        // Путь с PawnIO исключён из обычной поставки при любых правах.
        _ = elevated;
        return new(Name, null, "unverified");
#endif
    }

#if PROBE_BENCH_CPU
    // Связываемся с библиотекой Windows только после проверки прав.
    private IProbe? _probe;
    public void Dispose() => _probe?.Dispose();

    private sealed class BenchCpu : IProbe
    {
        private Computer? _computer;
        public string Metric => Name;

        public Observation Capture()
        {
            if (!PawnIo.IsInstalled) return new(Name, null, "no_driver");
            if (_computer == null)
            {
                _computer = new Computer { IsCpuEnabled = true };
                _computer.Open();
            }
            var cpus = _computer.Hardware.Where(hw => hw.HardwareType == HardwareType.Cpu).ToArray();
            if (cpus.Length != 1) return new(Name, null, cpus.Length == 0 ? "absent" : "ambiguous");
            cpus[0].Update();
            return Select(cpus[0].Sensors.Where(s => s.SensorType == SensorType.Temperature)
                .Select(s => (s.Name, (double?)s.Value)));
        }

        public void Dispose() => _computer?.Close();
    }
#else
    public void Dispose() { }
#endif
}
