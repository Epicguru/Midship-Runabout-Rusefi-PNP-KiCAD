//! Reads coolant temp, oil pressure, battery voltage and RPM from rusEFI's
//! verbose CAN broadcast and relays them to the Toyota cluster over BEAN.
//! Also bridges the BEAN A/C compressor request to the A/C outputs and to
//! rusEFI over CAN.
//!
//! At power-up the warning lights blink (see `BLINK_*` below).
//!
//! A watchdog resets the board if the main loop hangs or our BEAN frames stop
//! going out, and a fault record that survives those resets says what happened
//! (see `fault.rs`).

#![no_std]
#![no_main]

mod bean;
mod fault;

use esp_hal::Blocking;
use esp_hal::clock::CpuClock;
use esp_hal::gpio::{Input, InputConfig, Io, Level, Output, OutputConfig};
use esp_hal::main;
use esp_hal::time::{Duration, Instant};
use esp_hal::twai::{BaudRate, EspTwaiFrame, Id, StandardId, Twai, TwaiConfiguration, TwaiMode};
use esp_println::{print, println};
use fault::{Phase, set_phase};

esp_bootloader_esp_idf::esp_app_desc!();

// rusEFI verbose CAN broadcast (scales from rusEFI_CAN_verbose.dbc)
const RUSEFI_CAN_BASE: u32 = 0x200; // change if verboseCanBaseAddress isn't default
const RUSEFI_MSG_SPEEDS: u32 = RUSEFI_CAN_BASE + 1;
const RUSEFI_MSG_SENSORS1: u32 = RUSEFI_CAN_BASE + 3;
const RUSEFI_MSG_SENSORS2: u32 = RUSEFI_CAN_BASE + 4;
const RUSEFI_TEMP_OFFSET: f32 = 40.0;
const RUSEFI_PRESSURE_SCALE: f32 = 0.03333333;
const RUSEFI_VOLTAGE_SCALE: f32 = 0.001;

const OIL_PRESSURE_WARN_KPA: f32 = 50.0;
const CHARGE_WARN_VOLTS_ENGINE_OFF: f32 = 13.0;
const CHARGE_WARN_VOLTS_ENGINE_ON: f32 = 11.8;

const AC_MIN_RPM: f32 = 700.0;

// Engine temp gauge byte: 90 is the bottom of the dial and 255 the top. The
// cluster holds the needle mid-scale for anything from 165 to 212.
const TEMP_GAUGE_MIN: u8 = 90;
const TEMP_GAUGE_MAX: u8 = 255;

// Warning lights byte bits.
const LIGHT_OIL: u8 = 0x10;
const LIGHT_CHARGE: u8 = 0x20;

// Start-up blink: BLINK_LIGHTS stay on for BLINK_START_DELAY_MS, then blink
// BLINK_TIMES times over BLINK_DURATION_MS. The first non-zero RPM from rusEFI,
// cranking included, abandons it. The temp needle shows the real coolant
// temperature throughout.
const BLINK_START_DELAY_MS: u64 = 3000;
const BLINK_DURATION_MS: u64 = 3000;
const BLINK_TIMES: u64 = 3;
// Add a light's bit here to blink it too.
const BLINK_LIGHTS: &[u8] = &[LIGHT_OIL, LIGHT_CHARGE];

// How often the temp and lights messages go out: often enough during the
// blink for crisp on/off steps, once a second otherwise.
const BLINK_SEND_INTERVAL_MS: u64 = 100;
const GAUGE_SEND_INTERVAL_MS: u64 = 1000;

// The watchdog is only fed while one of our BEAN frames has finished sending
// within this time. We send one at least every second.
const BEAN_HEALTHY_MS: u64 = 3000;
// How often the fault record and BEAN failure count are printed.
const STATUS_INTERVAL_MS: u64 = 10_000;

// e.g. 01 63 13 D7 00 5E 7E 40 = relay off, 01 A3 13 D7 40 B4 7E 40 = relay on.
// Bit 6 of the data byte is the car's own compressor relay command, after its
// interlocks. The PRI/ML byte alternates and is ignored.
const BEAN_AC_DID: u8 = 0x13;
const BEAN_AC_MID: u8 = 0xD7;
const BEAN_AC_COMPRESSOR_RELAY_BIT: u8 = 0x40;

const AC_REQUEST_CAN_ID: u16 = 0x353;
// Assumes the Lua script's `data[8]` is 1-indexed, i.e. byte 7 here.
const AC_REQUEST_BYTE_INDEX: usize = 7;

#[derive(Default)]
struct CanData {
    rpm: f32,
    coolant_c: f32,
    oil_pressure_kpa: f32,
    batt_volts: f32,
    last_rx_millis: u64,
    frames: u32,
    last_id: u32,
}

fn millis() -> u64 {
    Instant::now().duration_since_epoch().as_millis()
}

/// Prints "123 ms ago", or "never" for None.
struct Ago(Option<u64>);

impl core::fmt::Display for Ago {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(ms) => write!(f, "{} ms ago", ms),
            None => write!(f, "never"),
        }
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

fn handle_can_frame(can: &mut CanData, frame: &EspTwaiFrame) {
    can.last_rx_millis = millis();
    can.frames += 1;

    let id = match frame.identifier() {
        Id::Standard(id) => id.as_raw() as u32,
        Id::Extended(id) => id.as_raw(),
    };
    can.last_id = id;
    let data = frame.data();
    match id {
        RUSEFI_MSG_SPEEDS if data.len() >= 2 => {
            can.rpm = u16::from_le_bytes([data[0], data[1]]) as f32;
        }
        RUSEFI_MSG_SENSORS1 if data.len() >= 3 => {
            can.coolant_c = data[2] as f32 - RUSEFI_TEMP_OFFSET;
        }
        RUSEFI_MSG_SENSORS2 if data.len() >= 8 => {
            can.oil_pressure_kpa =
                u16::from_le_bytes([data[2], data[3]]) as f32 * RUSEFI_PRESSURE_SCALE;
            can.batt_volts = u16::from_le_bytes([data[6], data[7]]) as f32 * RUSEFI_VOLTAGE_SCALE;
        }
        _ => {}
    }
}

/// Lights byte for `elapsed_ms` into the blink: BLINK_LIGHTS on for the first
/// half of each blink, off for the second.
fn blink_lights(elapsed_ms: u64) -> u8 {
    let half_blinks = elapsed_ms * BLINK_TIMES * 2 / BLINK_DURATION_MS;
    if half_blinks.is_multiple_of(2) {
        BLINK_LIGHTS.iter().fold(0, |mask, bit| mask | bit)
    } else {
        0
    }
}

fn temp_gauge_byte(value: f32) -> u8 {
    let byte = value.clamp(TEMP_GAUGE_MIN as f32, TEMP_GAUGE_MAX as f32) as u8;
    if byte == 213 {
        214 // fixes weird needle drop at 213
    } else {
        byte
    }
}

fn send_ac_request_can(twai: &mut Twai<'_, Blocking>, ac_on: bool) {
    let mut data = [0u8; 8];
    data[AC_REQUEST_BYTE_INDEX] = ac_on as u8;
    let frame = EspTwaiFrame::new(StandardId::new(AC_REQUEST_CAN_ID).unwrap(), &data).unwrap();

    let start = Instant::now();
    loop {
        match twai.transmit(&frame) {
            Ok(()) => return,
            Err(nb::Error::WouldBlock) if start.elapsed() < Duration::from_millis(10) => {}
            Err(_) => break,
        }
    }
    println!("CAN TX failed (AC request)");
}

/// Updates `ac_state` from the BEAN A/C message, ignoring frames that failed CRC.
fn check_bean_ac_message(msg: &bean::Message, ac_state: &mut Option<bool>) {
    // [0]=len [1]=type [2]=SOF [3]=PRI/ML [4]=DID [5]=MID [6]=data0 ...
    if msg[1] != b'R' {
        return;
    }

    if msg[4] == BEAN_AC_DID && msg[5] == BEAN_AC_MID {
        let compressor_on = msg[6] & BEAN_AC_COMPRESSOR_RELAY_BIT != 0;
        if *ac_state != Some(compressor_on) {
            *ac_state = Some(compressor_on);
            println!("AC compressor relay (BEAN) -> {}", on_off(compressor_on));
        }
    }
}

#[main]
fn main() -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let boot = fault::record_boot();
    let mut watchdog = fault::Watchdog::start(peripherals.RTC_TIMER);

    let mut io = Io::new(peripherals.IO_MUX);
    // BEAN RX = GPIO16, TX = GPIO17
    bean::begin(
        peripherals.GPIO16,
        peripherals.GPIO17,
        peripherals.TIMG1,
        &mut io,
    );

    let mut ac_clutch_relay = Output::new(peripherals.GPIO18, Level::Low, OutputConfig::default());
    let mut ac_fan = Output::new(peripherals.GPIO19, Level::Low, OutputConfig::default());
    let ac_pressure_switch = Input::new(peripherals.GPIO21, InputConfig::default());

    // The factory engine ECU (DID 0x13) has been removed, but other BEAN nodes
    // still send to it and expect an ACK, so we acknowledge in its place.
    bean::ack_msg(&[BEAN_AC_DID]);

    // CAN RX = GPIO14, TX = GPIO25
    let mut twai = TwaiConfiguration::new(
        peripherals.TWAI0,
        peripherals.GPIO14,
        peripherals.GPIO25,
        BaudRate::B500K,
        TwaiMode::Normal,
    )
    .start();

    let mut can = CanData::default();
    let mut ac_state: Option<bool> = None;
    let mut sent_ac_state: Option<bool> = None;

    let mut eng_temp = [0x62, 0x2C, 0x00]; // Engine Temp 90-255 deadzone 165-212
    let mut lights = [0x62, 0xD4, 0x00]; // BATT, OIL --11---- (32,16)
    let mut next_gauge_send = 0u64;
    // 0 = ready to start a new cycle, 1 = engTemp sent, waiting to send lights.
    let mut gauge_send_step = 0u8;
    let mut light_test_step = 0u8;
    // CAN receive diagnostics, printed every 2 s next to the no-data warning.
    let mut can_rx_errors = 0u32;
    let mut last_can_error = None;

    if cfg!(feature = "light-test") {
        println!("LIGHT TEST MODE: warning lights cycle off, 01, 02 ... 80, one step per second");
    }

    // Skipped in light-test builds, so their lights keep one step per second, and
    // after a recovery reset, which may happen while driving.
    let blink_start = millis();
    let mut blinking = !cfg!(feature = "light-test") && boot == fault::Boot::PowerOn;
    let mut next_status = STATUS_INTERVAL_MS;

    loop {
        watchdog.feed_if(bean::ms_since_tx_done() < BEAN_HEALTHY_MS);

        set_phase(Phase::CanReceive);
        loop {
            match twai.receive() {
                Ok(frame) => handle_can_frame(&mut can, &frame),
                Err(nb::Error::WouldBlock) => break,
                Err(nb::Error::Other(e)) => {
                    can_rx_errors += 1;
                    last_can_error = Some(e);
                    break;
                }
            }
        }

        set_phase(Phase::AcOutputs);
        // A/C outputs and CAN request: only when demanded, engine running and pressure OK.
        let enable_ac =
            ac_state == Some(true) && can.rpm > AC_MIN_RPM && ac_pressure_switch.is_high();
        ac_clutch_relay.set_level(enable_ac.into());
        ac_fan.set_level(enable_ac.into());
        if sent_ac_state != Some(enable_ac) {
            send_ac_request_can(&mut twai, enable_ac);
            sent_ac_state = Some(enable_ac);
            println!("AC request CAN (gated) -> {}", on_off(enable_ac));
        }

        set_phase(Phase::BeanReceive);
        while bean::available() > 0 {
            let msg = bean::get_msg();

            // T is our own frame, ending in the cluster's response byte (40 = OK).
            if msg[1] == b'R' || msg[1] == b'E' || msg[1] == b'T' {
                print!("{} ", msg[1] as char);
                for b in &msg[2..2 + msg[0] as usize] {
                    print!("{:02X} ", b);
                }
                println!();
            }

            check_bean_ac_message(&msg, &mut ac_state);
        }

        set_phase(Phase::BeanService);
        let bean_rx = bean::rx_stats();
        fault::note_bean_rx(bean_rx.ms_since_last);
        if let Some(flags) = bean::service() {
            fault::record_bean_recovery(flags);
            println!(
                "WARNING: BEAN driver stuck (flags {:#04X}), reset to idle. Last frame from another node {}",
                flags,
                Ago(bean_rx.ms_since_last)
            );
        }

        let current_millis = millis();

        if current_millis >= next_status {
            set_phase(Phase::Status);
            next_status = current_millis + STATUS_INTERVAL_MS;
            fault::print_record();
            println!(
                "BEAN: received {} frames from other nodes ({} bad CRC), last {}; {} of ours not acknowledged by the cluster",
                bean_rx.frames,
                bean_rx.bad_crc,
                Ago(bean_rx.ms_since_last),
                bean::tx_failures()
            );
        }

        // Stays at 0 until the start delay is over.
        let blink_elapsed = (current_millis - blink_start).saturating_sub(BLINK_START_DELAY_MS);
        if blinking && (can.rpm > 0.0 || blink_elapsed >= BLINK_DURATION_MS) {
            blinking = false;
            next_gauge_send = current_millis; // show the real values straight away
            if can.rpm > 0.0 {
                println!("Start-up blink abandoned, engine turning");
            } else {
                println!("Start-up blink done");
            }
        }

        if gauge_send_step == 1 && !bean::is_busy() {
            set_phase(Phase::LightsSend);
            let mut g = 0u8;
            let charge_threshold = if can.rpm > 0.0 {
                CHARGE_WARN_VOLTS_ENGINE_ON
            } else {
                CHARGE_WARN_VOLTS_ENGINE_OFF
            };
            if can.oil_pressure_kpa < OIL_PRESSURE_WARN_KPA {
                g |= LIGHT_OIL;
            }
            if can.batt_volts < charge_threshold {
                g |= LIGHT_CHARGE;
            }
            if blinking {
                g = blink_lights(blink_elapsed);
            }
            if cfg!(feature = "light-test") {
                // Step 0 is all off, then one bit at a time.
                g = if light_test_step == 0 {
                    0
                } else {
                    1 << (light_test_step - 1)
                };
                light_test_step = (light_test_step + 1) % 9;
            }
            lights[2] = g;
            // A frame may have started arriving since is_busy() above; try again next loop.
            if bean::send_if_idle(&lights) {
                println!(
                    "RPM {:.2} OilP {:.2}kPa Vbatt {:.2}V -> lights byte {:X}",
                    can.rpm, can.oil_pressure_kpa, can.batt_volts, g
                );

                gauge_send_step = 0;
            } else if cfg!(feature = "light-test") {
                // Repeat this step rather than skip it.
                light_test_step = (light_test_step + 8) % 9;
            }
        }

        if current_millis >= next_gauge_send && gauge_send_step == 0 && !bean::is_busy() {
            set_phase(Phase::TempSend);
            if current_millis.saturating_sub(can.last_rx_millis) > 2000 {
                println!("WARNING: no CAN data received recently - check wiring/bitrate/IDs");
            }
            if can.frames > 0 || can_rx_errors > 0 {
                println!(
                    "CAN frames {} (last id {:#X}), receive errors {} (last {:?})",
                    can.frames, can.last_id, can_rx_errors, last_can_error
                );
            }

            eng_temp[2] = temp_gauge_byte(can.coolant_c + 80.0);
            // A frame may have started arriving since is_busy() above; try again next loop.
            if bean::send_if_idle(&eng_temp) {
                println!("CLT {:.2}C -> gauge {}", can.coolant_c, eng_temp[2]);

                gauge_send_step = 1;
                next_gauge_send = current_millis
                    + if blinking {
                        BLINK_SEND_INTERVAL_MS
                    } else {
                        GAUGE_SEND_INTERVAL_MS
                    };
            }
        }
    }
}
