# How the dial's protocol was worked out

Notes from November 2026, on one Windows 11 PC with a Ulanzi D100H. The result is in
[docs/PROTOCOL.md](../docs/PROTOCOL.md). The scripts were throwaway tools and aren't kept.

## What Ulanzi Studio costs

Version 3.4.4, measured idle over 30 seconds.

| | |
| --- | --- |
| Processor | about 0.02% of an i9-13900HX |
| Memory | about 700 MB across 4 processes (main app 477 MB working set) |
| Threads | 141 in the main process |
| Installed size | 708 MB (Qt WebEngine, ffmpeg, Node, Python, virtual audio drivers) |
| Startup | `UlanziDeck.exe --autorun` from the per-user Run key |

It leaves the dial in connected mode when it exits, so the dial stays silent until it is switched off and
on.

## Steps and findings

| Step | How | Finding |
| --- | --- | --- |
| List the dial's HID collections and capture its input | Small programs on Windows' HID and raw input functions | Five collections. On its own, the dial sends only keyboard and consumer reports |
| Read Ulanzi's HID library | Disassembly | A C interface with callbacks `(deviceId, json)`. The vendor key `BF1C7D81` selects Ulanzi devices |
| Log every byte the library exchanges | The library in a test process, with its imports replaced | Report `0xFB`, 8-byte encrypted messages, a heartbeat every second |
| Decrypt the captures | The key already published for the Bluetooth path | The same TEA key works |
| Prove how the dial unlocks | The captures, worked through by hand | A 16-entry table XOR the host's challenge |
| Tests with the dial in hand | One control at a time | Which number each control has, live click strength, and handing the dial back with heartbeat 0 |
