# Rev A: major changes compared to the original

Rev A (October 2026) is the KiCAD rebuild of [@threepotMR2's original board](https://github.com/threepotMR2/Midship-Runabout-Rusefi-PNP-pcb) with these changes.

- 4-layer board: signal on the front and back, with two solid inner ground layers to reduce noise, especially under the VR circuits and the 3.3V regulator.
- The 3.3V LDO is replaced by an automotive-grade buck converter, which runs much cooler (the LDO made around 1.4–1.7W of heat in a sealed case).
- Protection on the relay outputs: TVS diodes on the high and low-side relay switches, and resettable 0.5A PTC fuses sized for the PhotoMOS.
- All spare pins on the 'magic 5th connector' are used: 4 analogue inputs (one with a 500k pull-down) and 1 digital input with a 10k pull-up.
- 1-pin male headers on the missing uaEFI slots, and gold-plated 3A headers throughout, so the uaEFI can sit in sockets and be swapped without desoldering.
- A second set of ESP32 female headers for probing and add-on wiring.
- A jumper for the CAN bus termination resistor.
- Test points on the main power rails, buses, VR signals and outputs.
