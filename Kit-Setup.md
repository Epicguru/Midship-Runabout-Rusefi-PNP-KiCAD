# Kit set-up guide

How to fit and set up the assembled plug-and-play kit in a manual MR2 Spyder (ZZW30). Read the [Disclaimer](README.md#disclaimer) first.

## Before you start

You will need:
- A wideband lambda sensor fitted in the exhaust, and a way to read it (see [Wideband](#wideband)).
- Optional, but recommended: a MAP sensor and an intake air temperature (IAT) sensor, to run speed density (see [Air metering](#air-metering)).
- A laptop with [TunerStudio](https://www.tunerstudio.com/) and a USB cable for the uaEFI.
- A multimeter.

**Remove all stock narrowband O2 sensors** before starting the engine. This ECU doesn't heat or read them, and they will be damaged if left in the exhaust.

## Jumpers

Check these before fitting the ECU. Each one is a 2.54 mm header with a removable shunt.

| Jumper | What it does | Setting |
|---|---|---|
| JP2 | 1ZZ or 2ZZ wiring | **2-3 for 1ZZ**, 1-2 for 2ZZ. Always fitted. |
| JP3 | 120 Ω CAN termination | Fit it if the ECU is at one end of the CAN bus. Remove it if your dash or logger already terminates that end. |
| JP4 | CAN transceiver speed | Fitted (high-speed CAN). Leave it fitted unless you know you need slope control. |
| JP1 | BEAN bus terminator | Open (not fitted). Only fit it if the BEAN bus has problems such as slow or missed messages. |

## Air metering

The kit is designed to run off the stock MAF sensor, so a MAP and IAT sensor aren't strictly needed. I haven't tested running on the MAF myself, though: my car runs speed density, on a MAP sensor (C11) and an IAT sensor (C10) wired to the middle connector. Speed density is still the recommended setup.

## Middle connector

The middle (17-pin) connector carries everything that isn't on the stock harness: the wideband, MAP, extra analogue inputs and CAN.

Pin layout:

| | | | | | |
|---|---|---|---|---|---|
| C6 | C5 | C4 | C3 | C2 | C1 |
| C12 | C11 | C10 | C9 | C8 | C7 |
| C17 | C16 | *(empty)* | C15 | C14 | C13 |

| Pin | uaEFI pin | Function | Used by the included tune for |
|---|---|---|---|
| C1 | E3 (Heater) | Wideband heater low side | Not used |
| C2 | E6 (Vm) | Wideband virtual ground | Not used |
| C3 | E1 (12V) | Wideband heater +12 V | Not used |
| C4 | E5 (Ip) | Wideband pump current | Not used |
| C5 | E2 (Rtrim) | Wideband trim/cal resistor | Not used |
| C6 | E4 (Un) | Wideband Nernst cell (Un) | Not used |
| C7 | A8 (12V) | +12 V switched (main relay), same as ECU +B | External wideband controller power |
| C8 | A3/A4/C8 (GND) | Power ground | External wideband controller ground |
| C9 | D5 (FLEX) | Flex-fuel sensor input | Spare |
| C10 | C4 (PPS2) | Analogue input, with a 4.7 kΩ pull-up to +5 V on the board | IAT sensor (other leg to C12) |
| C11 | D9 (MAP) | MAP sensor signal | MAP sensor |
| C12 | C13 (GNDA) | Sensor ground | IAT, MAP and wideband signal ground |
| C13 | C2 (5V) | +5 V sensor supply | MAP sensor supply |
| C14 | C14 (TPS2) | Analogue input | Wideband controller's analogue output |
| C15 | C15 (AUX3) | Analogue input (fuel pressure / AUX3) | Electronic wastegate position sensor |
| C16 | D7 (CAN H) | CAN high | CAN bus (dash, logger, gauges) |
| C17 | D8 (CAN L) | CAN low. 120 Ω termination through jumper JP3 | CAN bus |

Use C12 (sensor ground) for sensor signal grounds, not C8 (power ground). Only connect sensors to C13 (+5 V); it isn't meant to power anything else.

### Wideband

You can use either:
- **The uaEFI's on-board wideband controller:** wire a Bosch LSU 4.9 sensor to C1–C6 and turn the on-board wideband on in the tune.
- **An external wideband controller** (this is what the included tune uses): power it from C7 and C8, and connect its analogue output to C14 and its signal ground to C12. Set the AFR calibration in the tune to match your controller.

## Fitting

1. Disconnect the battery negative.
2. Remove the stock ECU and unplug its four harness connectors.
3. Plug the four harness connectors into the kit, and the middle connector if you have wired one. Push each one in until it latches.
4. Secure the kit in the stock ECU's place, in the [3D printed case](README.md#3d-printed-case) or similar.
5. Reconnect the battery.

Keep the stock ECU, so you can swap back if you need to move the car.

## First power-up

1. Turn the key to ON (don't start the engine). The main relay should click and the fuel pump should prime for a moment.
2. Connect the uaEFI to the laptop over USB and open TunerStudio. Load a tune suited to your engine (see [The included tune](#the-included-tune)). If TunerStudio says the project and ECU tunes differ, choose the one you want to keep, then burn it.
3. Check the sensors against what you expect, with the engine cold:
   - If you have a MAP sensor, it reads the same as baro, about 95–103 kPa.
   - Coolant and intake air temperatures read about ambient.
   - TPS reads 0 % closed and 100 % wide open, smoothly in between. If not, run TunerStudio's TPS calibration.
   - Battery voltage matches a multimeter at the battery, within about 0.2 V.
   - Once warm, the wideband reading in TunerStudio matches your wideband controller's own display.
4. Use TunerStudio's output tests (with the fuel pump fuse pulled for the injector tests) to check each injector and coil fires on the right cylinder, and that the fuel pump, fan and idle valve respond.
5. With everything off, measure the resistance between C16 and C17. About 60 Ω means the CAN bus is terminated at both ends. About 120 Ω means one end isn't terminated; about 40 Ω means there's one terminator too many (check JP3).

## Instrument cluster and A/C

The ESP32 on the board comes flashed with the [ESP32 firmware](Firmware/README.md). It drives the temperature gauge and the oil and charge warning lights, and passes the A/C request to the uaEFI. At key-on the oil and charge lights stay on for 3 seconds, then blink 3 times: this is normal.

It needs rusEFI's CAN broadcast turned on, and for A/C, the Lua script that is in the included tune.

## The included tune

**The [included tune](Tune/) will very likely not run your engine unless your car is set up exactly like mine.** It was made for my turbocharged 1ZZ, with 550cc injectors, a MAP sensor (speed density, not the stock MAF), an external wideband controller, an electronic wastegate and my own sensor wiring. On any other setup, the fuelling, ignition, sensor and output settings will be wrong. Use it only as a reference for settings, such as the trigger, pin assignments, CAN broadcast and the Lua script, and build your own tune or start from a base map for your engine. It was made with rusEFI firmware `master.2026.10.21.uaefi.866378657` (the [2026-10-21 nightly](https://github.com/rusefi/rusefi/releases/tag/2026-10-21)); older firmware has known problems with the on-board baro sensor and the Lua script.
