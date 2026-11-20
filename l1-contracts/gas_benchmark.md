# Gas Benchmark Report

## Configuration

| Parameter             |       Value |
|-----------------------|-------------|
| Slot Duration         |          72 |
| Epoch Duration        |          32 |
| Target Committee Size |          48 |
| Mana Target           | 100,000,000 |
| Proofs per Epoch      |        2.00 |

## No Validators

| Function             | Avg Gas | Max Gas | Calldata Size | Calldata Gas |
|----------------------|---------|---------|---------------|--------------|
| propose              | 186,714 | 212,897 |           996 |       15,936 |
| submitEpochRootProof | 921,230 | 962,027 |        14,116 |      225,856 |
| setupEpoch           |  32,042 | 113,837 |             - |            - |

**Avg Gas Cost per Second**: 3,406.8 gas/second
*Epoch duration*: 0h 38m 24s

## Validators

| Function             |   Avg Gas |   Max Gas | Calldata Size | Calldata Gas |
|----------------------|-----------|-----------|---------------|--------------|
| propose              |   315,111 |   343,025 |         4,516 |       72,256 |
| submitEpochRootProof | 1,504,154 | 1,604,256 |        16,612 |      265,792 |
| aggregate3           |   364,043 |   377,457 |             - |            - |
| setupEpoch           |    46,504 |   547,670 |             - |            - |

**Avg Gas Cost per Second**: 5,702.4 gas/second
*Epoch duration*: 0h 38m 24s

