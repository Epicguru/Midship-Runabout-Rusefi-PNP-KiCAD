# AdapterESP32: BEAN bridge

Firmware for the ESP32 built into the ECU adapter board. It connects the rusEFI ECU (CAN) to the 2005 MR2's body network (Toyota BEAN), which runs the instrument cluster and the A/C. It's written in Rust on `esp-hal`, with no OS, and replaces the old C++ `BEAN_Banger` Arduino sketch.

The ESP32 is powered with the ECU, so it starts at key-on along with the ECU's Lua script.

## What it does

- **Instrument cluster:** reads coolant temperature, oil pressure, battery voltage and RPM from rusEFI's verbose CAN broadcast (base ID 0x200, 500 kbit/s), and sends the cluster's messages over BEAN about once a second:
  - The engine temperature needle.
  - The warning lights: oil below 50 kPa, and charge below 13.0 V with the engine stopped or 11.8 V with it running.
- **Start-up blink:** the oil and charge lights stay on for 3 s after power-up, then blink 3 times over 3 s. The temperature needle shows the real coolant temperature from the start; there is no needle sweep. Any RPM from the ECU stops the blink, including during the delay. It's skipped after a recovery reset (see below), which may happen while driving. To blink another light too, add its bit to `BLINK_LIGHTS` in `src/main.rs`.
- **A/C:** reads the car's compressor relay command from BEAN. If the engine is above 700 rpm and the pressure switch is closed, it switches the clutch relay and fan outputs on and sends the request to the ECU on CAN ID 0x353. The ECU's Lua script passes it to rusEFI's A/C logic, which raises the idle.
- **Acknowledgements for the removed factory ECU:** the factory engine ECU (BEAN ID 0x13) is gone, so the bridge acknowledges BEAN messages sent to it in its place.

The BEAN driver is in `src/bean.rs`, a port of fiztech-code's BeanMPX. Its bit timing hasn't been checked with a scope on a real BEAN bus yet.

## Recovering from faults

The bridge used to stop sending to the cluster now and then until the power was cycled: the temperature needle dropped below cold and the warning lights froze. The old C++ `BEAN_Banger` sketch did the same, so the fault isn't from the Rust port. The suspected cause, a race that can stop the driver's timer before its acknowledgement has finished, is in the C++ driver too, and the port copied it. The bridge has always run on the same adapter board, though, so a hardware fault in the BEAN interface isn't ruled out. The fault record below helps tell the two apart.

Three things now keep it running and record what happened (`src/fault.rs`):

- **BEAN driver guard.** If the driver stays busy (receiving, sending or acknowledging) for more than 50 ms, far longer than any frame takes, the main loop resets it to idle and releases the bus. The driver also no longer stops its timer while an acknowledgement is still going out, which could leave it busy for good with the TX pin holding the bus.
- **Watchdog.** The RTC watchdog resets the board if it isn't fed for 2 s. The main loop feeds it only while one of our BEAN frames has finished sending in the last 3 s, so a hung loop or a stalled driver gives a reset after at most about 5 s. A panic prints its message and backtrace, then resets straight away instead of halting.
- **Fault record.** Counts of watchdog resets, panics, brown-outs, other resets and driver recoveries, plus where the loop was when the watchdog fired, the last stuck driver state and the last panic location. It also tracks how long the other BEAN nodes had been silent when the watchdog fired and at the last driver recovery, and the longest silence since power-on. If the others went quiet too, the whole bus was jammed, not just our side of it. That fits the handbrake light sometimes coming on during an event, since the bridge never sets that light. It's kept in RTC memory, so it survives those resets but not a power cycle.

The record is printed at boot and every 10 s. To read it after an event, connect the laptop **before switching the ignition off** and open the monitor without resetting the board:

```bash
espflash monitor --no-reset
```

The ESP32 reports a reset from the EN button or from a monitor that resets the board as a power-on reset, which clears the record.

## Pins

| Function | ESP32 GPIO |
|---|---|
| BEAN RX / TX | 16 / 17 |
| CAN RX / TX (through a CAN transceiver) | 14 / 25 |
| A/C clutch relay output | 18 |
| A/C fan output | 19 |
| A/C pressure switch input | 21 |

## Building and flashing

You need:

- **The `esp` Rust toolchain for the ESP32's Xtensa CPU.** Install it with [espup](https://github.com/esp-rs/espup) (`cargo install espup`, then `espup install`). `rust-toolchain.toml` selects it automatically. On Linux and macOS, run `. ~/export-esp.sh` in each new shell first.
- **espflash** (`cargo install espflash`).

Connect the ESP32 over USB. Then, from this folder:

```bash
cargo run --release
```

This builds the firmware, flashes it and opens the serial monitor. `.cargo/config.toml` sets espflash as the runner. Press Ctrl+C to leave the monitor.

espflash picks the serial port itself, or asks if there's more than one. To choose the port, set `ESPFLASH_PORT` (for example `COM5` on Windows or `/dev/ttyUSB0` on Linux):

```bash
ESPFLASH_PORT=COM5 cargo run --release
```

In PowerShell, run `$env:ESPFLASH_PORT = "COM5"` first, then `cargo run --release`. Run `espflash board-info` to check that the board is detected.

Other useful commands:

| Task | Command |
|---|---|
| Build only | `cargo build --release` |
| Flash an existing build without rebuilding | `espflash flash --monitor --chip esp32 target/xtensa-esp32-none-elf/release/adapter_esp32` |
| Open the serial monitor only | `espflash monitor` |
| Build and flash the light-test build | `cargo run --release --features light-test` |

The light-test build ignores oil pressure and battery voltage. It turns the warning lights off, then turns on each bit of the lights byte by itself, one step a second, so you can see which light each bit controls. It skips the start-up blink.

## Serial output

The monitor shows what the bridge sends and receives:

- Every BEAN frame received (`R`, or `E` for one that failed the CRC check).
- The coolant temperature and the gauge byte sent for it.
- The warning-lights byte.
- A/C state changes.
- A warning when no CAN data has arrived for 2 s.
- The boot reason and the fault record (see [Recovering from faults](#recovering-from-faults)).
- Every 10 s, the number of BEAN frames received from other nodes (and how many failed the CRC check), how long ago the last one arrived, and how many of our frames the cluster didn't acknowledge.
- A warning whenever the BEAN driver guard resets the driver.
