### Original Repo:
https://github.com/threepotMR2/Midship-Runabout-Rusefi-PNP-pcb

## MRR Epicguru Fork
This is a fork of [@threepotMR2](https://www.youtube.com/@threepotMR2)'s Midship Runabout RusEFI project, which aims to be an affordable Plug & Play programmable ECU for the 1ZZFE or 2ZZ MR2 Spyder.  
**This repo currently holds Revision B of the board (November 2026).**  
**[Download the latest production files here (Gerbers, BOM, CPL)](https://github.com/Epicguru/Midship-Runabout-Rusefi-PNP-KiCAD/releases/latest)**  

<img src="Readme%20Images/rev-b-assembled.png" alt="Assembled Rev B board in its 3D printed case" width="60%">

## Who is it for?
If you have a **manual transmission** MR2 Spyder (ZZW30) with a 1ZZ or 2ZZ engine, this might be for you.  
It is intended for people who want to do forced induction (Turbo or Supercharger) but it can also run a naturally aspirated engine.  
This PCB acts as an adapter between the car's stock wiring and a [uaEFI Ultra Affordable EFI](https://www.shop.rusefi.com/shop/p/uaefi-ultra-affordable-efi). It is as close to plug-and-play as possible, but you will still need to be comfortable with some simple soldering and sensor installation.  
The uaEFI is a great, open platform. It is ideal for people who want to control every aspect of their car, not just the engine but also everything surrounding. Most professional tuners should be able to work with it, but it's also perfect for tuning at home with minimal experience.  

## How do I get it?
You can buy and assemble everything listed below under Requirements, or you can buy a pre-made kit from me (depending on availability).  

If you want to manufacture these PCBs, I recommend JLCPCB. If you want to make an account with them, please use my [referral code](https://jlcpcb.com/?from=EHREHRFFUMES)!  
You need to download the [three files here](https://github.com/Epicguru/Midship-Runabout-Rusefi-PNP-KiCAD/releases/latest): two .csv files (BOM and CPL) and a .zip (Gerber) file. Then upload those the JLCPCB's PCB order page, enable Assembly, and follow the instructions through to the end.

If you want to buy the assembled kit, [please submit this form](https://forms.gle/Uv8PAnZjkWmiK6dD9) and I will get back to you as soon as possible. The form contains details of everything included. Once you have it, follow the [kit set-up guide](Kit-Setup.md).

## Disclaimer
- **No guarantee.** I have built and tested this ECU on my own car (1ZZ Turbo), but I can't guarantee it will work correctly in yours, or that every board or kit built from these files will be free of faults.
- **Use at your own risk.** I can't be held liable for any damage, injury or other problems that come from building, installing or using it. That includes damage to your engine, your car's wiring or other parts of the car.
- **Provided as-is.** The design files, firmware and any kits are provided as-is, with no warranty and no guarantee of support.
- **Intended for track use only.** Replacing the stock ECU may not be street legal or meet emissions regulations where you live. Check your local laws before using it on public roads.

## Requirements
This is everything you need to assemble the ECU.
- This adapter board PCB with all components assembled, by JLCPCB for example.
- ZZW30 with the stock 1ZZ or swapped 2ZZ engine.
- A wideband lambda sensor installed in the exhaust. All stock narrowband (O2) sensors MUST be removed, they are not compatible with this system and they will be damaged unless removed.
- A [uaEFI](https://www.shop.rusefi.com/shop/p/uaefi-ultra-affordable-efi) board, without the connectors. PRO version is compatible but optional.
- Wiring harness connector: **TE Connectivity 8-5353015-1**
- Middle connector: **TE Connectivity 353027-1** + pins and wires.
- An ESP32 devkit **(30-pin DOIT ESP32 DevKit V1)**, flashed with the [ESP32 firmware](Firmware/README.md).
- Female headers for uaEFI, need 14: **Samtec SSW-102-02-G-D**
- Female headers for uaEFI, need 12: **Samtec SSW-101-02-G-S**
- 11mm M3 standoffs for uaEFI mounting, need 4.
- A soldering iron to solder the headers on to the uaEFI.
- Optional: a 3D printed case, see below.

## 3D printed case
A two-part case for the ECU. These are designed to be 3D printed. PETG or ASA are the recommended materials.  
The ECU is also designed to fit inside the stock 1ZZ ECU case, though I do not think it is worth dissassembling - find someone local to print this for you at low cost.  
If you are ordering a kit from me, I can accomodate custom designs on the case.  
- [Base.step](Case/Base.step)
- [Lid.step](Case/Lid.step)
- Around 15 M3 heat inserts, no longer than 7mm.
- 6 M5 heat inserts, no longer than 5mm.
- Around 10 11mm M3 countersunk screws.
- Around 10 3-5mm M3 screws + washers.

The 3D printed case has the exact same dimensions and mounting points as the stock ECU, so it fits in the same place using the same brackets.

## ESP32 firmware
The ESP32 bridges the uaEFI to the car's instrument cluster and A/C over Toyota's BEAN bus. The compiled firmware, the source code and short flashing instructions are in [Firmware](Firmware/README.md).

## Tune
My own tune is in [Tune](Tune/) as a TunerStudio project: open the folder in TunerStudio as an existing project. It was made for my car (turbocharged 1ZZ, 550cc injectors, Garrett GTX2860-style turbo, air-to-water intercooler), so it will very likely not run an engine that isn't set up exactly the same: use it as a reference only, not as a base map. It also contains the Lua script that passes the A/C request from the ESP32 to rusEFI.

## Revisions
| Rev | Date | What |
|---|---|---|
| [A](Revisions/Rev-A.md) | October 2026 | First production order: the KiCAD rebuild of the original board, with [these changes](Revisions/Rev-A.md) compared to the original. |
| [B](Revisions/Rev-B.md) | November 2026 | **Current.** New BEAN interface, output clamps, knock input resistor, crank VR passives for 9000 rpm, wire pads for the uaEFI's high-current pins and more. See [Rev B changes](Revisions/Rev-B.md). |

Compared to the original, this has been done in [KiCAD 10](https://www.kicad.org/), which is free open source schematic and PCB design software. If you also use the [JLCPCB Tools plugin](https://github.com/bouni/kicad-jlcpcb-tools) then you will get all parts ready to send for manufacturing with JLCPCB in one click. The rotation and position of every part is already corrected for JLC's placement, so the preview on JLC's order page should need no fixing.  

<p align="center">
  <img src="Readme%20Images/image.png" alt="alt text" width="49%">
  <img src="Readme%20Images/image-2.png" alt="alt text" width="49%">
  <br>
  <img src="Readme%20Images/image-7.png" alt="alt text" width="49%">
  <img src="Readme%20Images/image-8.png" alt="alt text" width="49%">
</p>
