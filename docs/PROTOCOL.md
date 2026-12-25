# Ulanzi D100H protocol (as used by Project Night Sky)

Everything here was captured or verified on a real D100H (firmware 1.4.4) on 2026-11-02.
The code lives in `crates/nightsky-protocol`; its tests use the captured bytes below.

## Transport

- Bluetooth LE HID device, VID `0xFFF1`, PID `0x0082` ("Ulanzi Dial").
- Five HID collections: keyboard, mouse, consumer (volume/media), vendor `0xFFF1/1`, vendor `0xFFFD/1`.
- Project Night Sky uses the `0xFFFD` collection: report ID `0xFB`, 65-byte input and output reports.
- Each report carries 16 plaintext bytes as two TEA-encrypted 8-byte blocks, then zeros.

## Cipher

- TEA, 32 rounds, delta `0x9E3779B9`, blocks as two little-endian `u32`.
- Key bytes `CA BA A5 CA 6D 8A 2A BC BA 9E 5A CA CA 8B B8 9B` (four little-endian words).
- Check value: `enc(00 00 00 00 00 00 00 00) = 38 90 C4 99 A3 60 AA AD`.
- Key first published by [bitboxx/ulanzi-d100h](https://github.com/bitboxx/ulanzi-d100h/blob/main/PROTOCOL.md) (BLE GATT path); the HID path uses the same cipher.

## Message layout

`[class] [page] [prop] [kind] [data...]` with kind `01` get, `04` set; replies add `0x10` (`11`, `14`).

| Purpose | Host sends | Dial replies |
| --- | --- | --- |
| Handshake | `06 02 05 01 c0 c1 c2 c3 c4` (5 random bytes) | `06 02 05 11 idx v0 v1 v2 v3` |
| Heartbeat (stay connected) | `06 01 23 00 01` every 1 s | `06 01 23 10 01` |
| Hand back to normal mode | `06 01 23 00 00` | `06 01 23 10 00` |
| Firmware version | `01 04 04 01` | `01 04 04 11 40 00 37 28 28 01 01 04 04 26 09 21` = 1.4.4 at bytes 10..13 |
| Battery | `01 01 02 01` | `01 01 02 11 mv_lo mv_hi ..` |
| Sleep time | `01 01 42 01` | `01 01 42 11 s_lo s_hi` (7200 s on 2026-11-02, 3600 s after the reset below) |
| Knob click strength | `01 06 40 01` / `01 06 40 04 v` | `01 06 40 11 v` / `01 06 40 14 v` |
| Vibration params | `01 07 35 01` / `01 07 35 04 t0 t1 t2 t3 i` | same with `11` / `14`; no felt effect yet |

Handshake check: `value == TABLE[idx] XOR le32(c1..c4)` with the 16-entry table in
`crates/nightsky-protocol/src/auth.rs`. The dial proves it is genuine; it does not check the host.
The code still calls this step `Unlock`, as in `Command::Unlock` and `Message::UnlockReply`.

## Pushed by the dial

| Message | Bytes |
| --- | --- |
| Key / knob event | `8b 10 idx state` (state `01` down, `00` up; knob notches send `01` only) |
| Battery (every 20 s) | `0b 7b mv_lo mv_hi 00 pct` |
| Charging status | `8b 6f status` |
| Nap | `8b 0d 01`, repeated about 6 times, 3 minutes after the last input |
| Awake again | `8b 0d 00`, just before the input that woke it |

## Control index map

| Index | Control |
| --- | --- |
| 1, 2, 3 | Top keys: left (previous track), middle (play/pause), right (next track) |
| 4 | Side key, left upper (paste) |
| 5 | Side key, right upper (redo) |
| 6 | Side key, left lower (copy) |
| 8 | Side key, right lower (undo) |
| 7 | Knob press (one down+up pair, sent on release: no hold timing). Also sent on release after a press and turn: Project Night Sky drops that one |
| 9 / 10 | Knob turn left / right, one event per haptic notch |
| 11 / 12 | Knob pressed + turned left / right (11 inferred from 12) |

## Stored shortcuts (normal mode)

Captured with raw input on 2026-11-04, with Ulanzi Studio uninstalled. Media and volume go out
on the consumer collection (report `02 lo hi`, `02 00 00` on release), shortcuts on the keyboard
collection. About 0.5 s after each control the dial sends an all-zero consumer and mouse report.

| Control | Sends |
| --- | --- |
| Top left / middle / right | Consumer `B6` previous, `CD` play/pause, `B5` next |
| Side upper left / right | Ctrl+V / Ctrl+Y |
| Side lower left / right | Ctrl+C / Ctrl+Z |
| Knob turn right / left | Consumer `E9` / `EA` (volume up / down), one per notch |
| Knob click | Consumer `E2` (mute), sent on release; a long hold sends the same |
| Knob press + turn | Volume up / down per notch, no mute on release |

Project Night Sky resumes a paused dial on two `E2` presses from the dial within 700 ms (raw input,
consumer page, matched by the device name's VID and PID).

## Behaviour notes

- While a session is up and the heartbeat runs, the dial sends no keyboard or
  consumer HID reports: every input goes to the session only.
- `06 01 23 00 00` returns the dial to its stored shortcuts at once (no power cycle).
- In normal mode the knob sends about 5 consumer volume reports per notch.
- Command round trip: 20 to 30 ms. Fast spins: a notch every 15 to 30 ms.
- Setting click strength right before a notch changes how that notch feels
  (used for landmark clicks).

## Do not scan for commands

"Get" does not mean safe. On 2026-11-05 a scan of `01 01 xx 01` from `00` upward, one command every 40 ms, ended with
the dial gone from Bluetooth about 6 s in, near `xx` = `8d`, beside a live session. Writes failed with Windows error
1167 at `8e`. Later it came back blinking its first light, broadcasting as pairable on a new address
(such as `C0:00:00:00:00:01` becoming `C0:00:00:01:00:01`; both made up here), with the sleep time at 3600 s instead of 7200 s. Firmware stayed
1.4.4. Windows had to pair it again as a new device.

The likely cause is a settings reset from one of those commands, which was not isolated. Do not repeat the scan, and
send only the commands listed in this file. The vibration params read 0 and 0 afterwards, with nothing earlier to
compare against. The stored shortcuts have not been checked since.

The dial was napping when the scan began and woke 1.4 s into it (`8b 0d 00`), about 4.5 s before it dropped, so the
drop was not its idle sleep.

## Reading beside a live session

A second program can open the vendor channel while Project Night Sky holds the session. It gets its own copy of input reports,
including heartbeat replies and replies to its own get commands (checked 2026-11-05).

## Bluetooth addresses and pairing

- The bottom button holds the three device slots. Manuals say a short press changes slot and a hold of about 3 s
  starts pairing. Neither has been tested here.
- A blinking first light with the new address above was pairing mode. Windows treats a new address as a new device
  with the same name, so the old entry stays until it is removed.
- Project Night Sky finds the dial by VID and PID, so it connected to the new pairing with no change.

## Nap and sleep

- Three minutes after the last input the dial naps. The link and the session stay up, but it sends no battery reports
  and no heartbeat replies, and it does not answer a handshake, though a retry 5 s later worked (2026-11-06).
- The sleep time is counted from the nap: the link dropped 3624 s after the nap at sleep time 3600. A later press
  brings the link back, usually with one failed connect first.

## With the PC locked

Tested 2026-11-06 with the dial asleep at the moment of locking:

- An input woke the dial, and the link came back 2.7 s after the lock.
- The session started while the PC was locked, and every key and knob event reached both Project Night Sky and a second reader
  until the unlock, including with the PIN box on screen.
- Between the link coming back and the session starting, the knob sent volume reports to Windows and the vendor channel
  carried only `8b 10 41 01` then `8b 10 41 00`, whose meaning is unknown.
- Key actions that send keystrokes fail while locked. The dial's events still arrive.

## Open questions

- Does the dial leave connected mode by itself if the heartbeat stops (crash case)?
- Is there a one-shot vibration command?
- Does strength 0 remove the clicks completely?
- Does the D100H have an LED reachable by the "Dial mini LED" commands?
