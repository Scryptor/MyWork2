// Одна контрольная сумма на поток. CPU сверяет результат по формуле.
RWStructuredBuffer<uint> results : register(u0);

[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint sum = 0;
    [loop]
    for (uint i = 1; i <= 256; ++i)
    {
        uint x = id.x + i;
        sum += x * x;
    }
    results[id.x] = sum;
}
