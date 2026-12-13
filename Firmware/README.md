# ESP32 firmware

The ESP32 on the board is a bridge between the uaEFI (CAN) and the car's body network (Toyota BEAN). It drives the instrument cluster's temperature needle and oil/charge warning lights, and handles the A/C request from the car.

| File | What it is |
|---|---|
| [AdapterESP32.bin](AdapterESP32.bin) | Compiled firmware, ready to flash. |
| [AdapterESP32/](AdapterESP32/) | Source code (Rust). Its [README](AdapterESP32/README.md) explains what it does and how to build it. |

## How to flash

Flash the ESP32 devkit on its own, before plugging it into the board.

1. Download [AdapterESP32.bin](AdapterESP32.bin).
2. Connect the ESP32 to your computer with a USB data cable. If it isn't detected, install the USB driver for the chip on your devkit (CP210x or CH340).
3. Open the [ESP web flasher](https://espressif.github.io/esptool-js/) in Chrome or Edge, set the baud rate to 921600 and click **Connect**. Pick the ESP32's serial port.
4. Under Program, set **Flash Address** to `0x0`, choose `AdapterESP32.bin` and click **Program**.
5. When it finishes, unplug the ESP32 and plug it into the board.

If the flasher can't connect, hold the devkit's **BOOT** button while clicking Connect.

From the command line instead, with [espflash](https://github.com/esp-rs/espflash) or [esptool](https://github.com/espressif/esptool):

```
espflash write-bin 0x0 AdapterESP32.bin
esptool --chip esp32 write_flash 0x0 AdapterESP32.bin
```

## ECU setup

The firmware expects rusEFI's verbose CAN broadcast enabled (base ID 0x200, 500 kbit/s). For A/C, it sends the request to the ECU on CAN ID 0x353, which a Lua script in the tune passes to rusEFI's A/C logic.

## Credits

The BEAN driver (`src/bean.rs`) is a port of [BeanMPX](https://github.com/fiztech-code/BeanMPX) by fiztech, used under the MIT License (Copyright (c) 2020 fiztech).
