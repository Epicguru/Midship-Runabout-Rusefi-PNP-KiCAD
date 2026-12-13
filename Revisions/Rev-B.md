# Rev B changes

Rev B (November 2026) builds on [Rev A](Rev-A.md).

- **BEAN interface redesigned** after the Toyota ECM's own circuit. The old one (copied from the BeanMPX Arduino design) loaded the bus and pushed current into the 3.3V rail on every high bit, had no current limit on the transmitter (a shorted BEAN wire could draw several hundred mA through a tiny transistor) and burned ~0.2W in R22 whenever the bus was idle. The new one has a current-limited, slew-controlled driver (~80mA max), a Schmitt-trigger receiver (U87) so the ESP32 gets clean logic levels, a TVS on the bus, and a diode (D15) so other modules can't back-feed the board when the main relay is off. Firmware doesn't need any changes. There is also an optional Toyota-style bus terminator, off by default and enabled with jumper JP1.
- **Output clamps**: TVS diodes on the boost solenoid (D7), idle control valve (D8) and coolant fan relay (D10) outputs, plus a flyback diode on the idle control valve (D9). These outputs have no flyback diode on the uaEFI, so the switch-off spikes would otherwise land on its drivers. **If the idle valve is ever powered from anything other than the ECU's relayed +B, remove D9.**
- **Crank VR conditioning** passives changed, aiming for clean triggering up to 9000 rpm (not yet tested on the car): R71 220k, C72 560pF, R74 5.6k, C76 680pF, C75 not fitted. The cam side is unchanged.
- **Knock input** now goes through a 6M series resistor (three 2M resistors, R85/R90/R91), with spare through-hole pads (R87/R88) if you want a different value.
- **Oil pressure switch** input: R25 10k → 1k, so the switch now reads as a clean on/off (~0.45V closed, ~4.9V open) instead of sitting at ~2.5V. **Tune change:** treat AUX1 as a switch, or redo its analogue scaling.
