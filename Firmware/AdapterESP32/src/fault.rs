//! Watchdog, panic handler and a fault record that survives resets.
//!
//! The record lives in RTC fast RAM, which keeps its contents through a
//! watchdog, panic or brown-out reset but not through a power cycle. Note that
//! the ESP32 reports a press of the EN button, or a serial monitor resetting
//! the board, as a power-on reset, and that clears the record too. It is printed
//! at boot and every few seconds, so open the serial port without resetting the
//! board to read it after an event.

use core::panic::PanicInfo;

use esp_hal::peripherals::RTC_TIMER;
use esp_hal::ram;
use esp_hal::rtc_cntl::{Rtc, RwdtStage, SocResetReason};
use esp_hal::time::Duration;
use esp_println::println;

// The watchdog resets the chip if it isn't fed for this long. The main loop
// feeds it only while it is running and our BEAN frames are going out.
const WATCHDOG_TIMEOUT_MS: u64 = 2000;

const MAGIC: u32 = 0x4D52_4632; // "MRF2", changed whenever the layout below changes

// Word indices into RECORD.
const W_MAGIC: usize = 0;
const W_BOOTS: usize = 1;
const W_WATCHDOG_RESETS: usize = 2;
const W_PANICS: usize = 3;
const W_BROWNOUTS: usize = 4;
const W_OTHER_RESETS: usize = 5;
const W_LAST_RESET_REASON: usize = 6;
const W_BEAN_RECOVERIES: usize = 7;
const W_LAST_STUCK_FLAGS: usize = 8;
const W_PHASE: usize = 9;
const W_STARVED: usize = 10;
const W_WATCHDOG_PHASE: usize = 11;
const W_WATCHDOG_STARVED: usize = 12;
// Milliseconds since a BEAN frame from another node arrived: now, when the
// watchdog fired, at the last driver recovery, and the longest gap since
// power-on. RX_NONE means none had arrived since the board started.
const W_RX_SILENT_MS: usize = 13;
const W_WATCHDOG_RX_SILENT_MS: usize = 14;
const W_RECOVERY_RX_SILENT_MS: usize = 15;
const W_LONGEST_RX_GAP_MS: usize = 16;
const W_PANIC_LINE: usize = 17;
const W_PANIC_FILE: usize = 18;
const PANIC_FILE_WORDS: usize = 8;
const RECORD_WORDS: usize = W_PANIC_FILE + PANIC_FILE_WORDS;

const RX_NONE: u32 = u32::MAX;

#[ram(unstable(rtc_fast, persistent))]
static mut RECORD: [u32; RECORD_WORDS] = [0; RECORD_WORDS];

fn get(i: usize) -> u32 {
    unsafe { (&raw const RECORD).cast::<u32>().add(i).read_volatile() }
}

fn set(i: usize, v: u32) {
    unsafe { (&raw mut RECORD).cast::<u32>().add(i).write_volatile(v) }
}

fn increment(i: usize) {
    set(i, get(i).wrapping_add(1));
}

/// Where the main loop is, so a watchdog reset can say where it hung.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Phase {
    CanReceive = 1,
    AcOutputs = 2,
    BeanReceive = 3,
    BeanService = 4,
    LightsSend = 5,
    TempSend = 6,
    Status = 7,
}

pub fn set_phase(phase: Phase) {
    set(W_PHASE, phase as u32);
}

fn phase_name(phase: u32) -> &'static str {
    match phase {
        1 => "CAN receive",
        2 => "A/C outputs",
        3 => "BEAN receive",
        4 => "BEAN service",
        5 => "lights send",
        6 => "temp send",
        7 => "status print",
        _ => "unknown",
    }
}

/// How the chip came out of its last reset.
#[derive(Clone, Copy, PartialEq)]
pub enum Boot {
    /// Power-up, EN button or serial monitor reset.
    PowerOn,
    /// Watchdog, panic, brown-out or other recovery reset.
    Recovery,
}

/// Updates the fault record for this boot and prints it.
pub fn record_boot() -> Boot {
    if get(W_MAGIC) != MAGIC {
        for i in 0..RECORD_WORDS {
            set(i, 0);
        }
        set(W_MAGIC, MAGIC);
    }

    let reason = esp_hal::system::reset_reason();
    set(W_LAST_RESET_REASON, reason.map_or(0, |r| r as u32));
    increment(W_BOOTS);

    let boot = match reason {
        None | Some(SocResetReason::ChipPowerOn) => Boot::PowerOn,
        Some(
            SocResetReason::CoreRtcWdt
            | SocResetReason::Cpu0RtcWdt
            | SocResetReason::SysRtcWdt
            | SocResetReason::CoreMwdt0
            | SocResetReason::CoreMwdt1
            | SocResetReason::CpuMwdt0,
        ) => {
            increment(W_WATCHDOG_RESETS);
            // Keep what the loop was doing when the watchdog fired.
            set(W_WATCHDOG_PHASE, get(W_PHASE));
            set(W_WATCHDOG_STARVED, get(W_STARVED));
            set(W_WATCHDOG_RX_SILENT_MS, get(W_RX_SILENT_MS));
            Boot::Recovery
        }
        // Our panic handler ends with a software reset.
        Some(SocResetReason::CoreSw | SocResetReason::Cpu0Sw) => Boot::Recovery,
        Some(SocResetReason::SysBrownOut) => {
            increment(W_BROWNOUTS);
            Boot::Recovery
        }
        Some(_) => {
            increment(W_OTHER_RESETS);
            Boot::Recovery
        }
    };
    set(W_PHASE, 0);
    set(W_STARVED, 0);
    set(W_RX_SILENT_MS, RX_NONE);

    println!(
        "Boot: reset reason {:?} ({})",
        reason,
        if boot == Boot::PowerOn {
            "power-on"
        } else {
            "recovery"
        }
    );
    print_record();
    boot
}

pub fn record_bean_recovery(flags: u8) {
    increment(W_BEAN_RECOVERIES);
    set(W_LAST_STUCK_FLAGS, flags as u32);
    set(W_RECOVERY_RX_SILENT_MS, get(W_RX_SILENT_MS));
}

/// Call every loop with the time since the last BEAN frame from another node.
pub fn note_bean_rx(ms_since_last: Option<u64>) {
    let Some(ms) = ms_since_last else {
        set(W_RX_SILENT_MS, RX_NONE);
        return;
    };
    let ms = ms.min(RX_NONE as u64 - 1) as u32;
    set(W_RX_SILENT_MS, ms);
    if ms > get(W_LONGEST_RX_GAP_MS) {
        set(W_LONGEST_RX_GAP_MS, ms);
    }
}

/// Formats a silence time from the record, or "n/a" if the event never happened.
struct Silent(Option<u32>);

impl core::fmt::Display for Silent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            None => write!(f, "n/a"),
            Some(RX_NONE) => write!(f, "none received since boot"),
            Some(ms) => write!(f, "{} ms", ms),
        }
    }
}

/// Prints the fault record on one line, plus the last panic if there was one.
pub fn print_record() {
    println!(
        "Faults since power-on: boots {}, watchdog resets {} (last in {}{}), panics {}, \
         brown-outs {}, other resets {}, BEAN driver recoveries {} (last stuck flags {:#04X})",
        get(W_BOOTS),
        get(W_WATCHDOG_RESETS),
        phase_name(get(W_WATCHDOG_PHASE)),
        if get(W_WATCHDOG_STARVED) != 0 {
            ", BEAN frames not going out"
        } else {
            ""
        },
        get(W_PANICS),
        get(W_BROWNOUTS),
        get(W_OTHER_RESETS),
        get(W_BEAN_RECOVERIES),
        get(W_LAST_STUCK_FLAGS),
    );
    println!(
        "BEAN silence from other nodes: longest gap {} ms, when the watchdog last fired {}, \
         at the last driver recovery {}",
        get(W_LONGEST_RX_GAP_MS),
        Silent((get(W_WATCHDOG_RESETS) > 0).then(|| get(W_WATCHDOG_RX_SILENT_MS))),
        Silent((get(W_BEAN_RECOVERIES) > 0).then(|| get(W_RECOVERY_RX_SILENT_MS))),
    );
    if get(W_PANICS) > 0 {
        let mut file = [0u8; PANIC_FILE_WORDS * 4];
        for (w, chunk) in file.chunks_mut(4).enumerate() {
            chunk.copy_from_slice(&get(W_PANIC_FILE + w).to_le_bytes());
        }
        let len = file.iter().position(|&b| b == 0).unwrap_or(file.len());
        let file = core::str::from_utf8(&file[..len]).unwrap_or("?");
        println!("Last panic at {}:{}", file, get(W_PANIC_LINE));
    }
}

pub struct Watchdog {
    rtc: Rtc<'static>,
}

impl Watchdog {
    pub fn start(rtc_timer: RTC_TIMER<'static>) -> Self {
        let mut rtc = Rtc::new(rtc_timer);
        rtc.rwdt.set_timeout(
            RwdtStage::Stage0,
            Duration::from_millis(WATCHDOG_TIMEOUT_MS),
        );
        rtc.rwdt.enable();
        rtc.rwdt.feed();
        Self { rtc }
    }

    /// Feeds the watchdog if `healthy`, and notes in the record when it isn't,
    /// so the reset that follows can say why.
    pub fn feed_if(&mut self, healthy: bool) {
        if healthy {
            self.rtc.rwdt.feed();
            set(W_STARVED, 0);
        } else {
            set(W_STARVED, 1);
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    increment(W_PANICS);
    if let Some(location) = info.location() {
        set(W_PANIC_LINE, location.line());
        // Keep the end of the path, which names the file.
        let path = location.file().as_bytes();
        let tail = &path[path.len().saturating_sub(PANIC_FILE_WORDS * 4)..];
        let mut file = [0u8; PANIC_FILE_WORDS * 4];
        file[..tail.len()].copy_from_slice(tail);
        for (w, chunk) in file.chunks(4).enumerate() {
            set(
                W_PANIC_FILE + w,
                u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]),
            );
        }
    }

    println!();
    println!("====================== PANIC ======================");
    println!("{}", info);
    println!("Backtrace:");
    for frame in esp_backtrace::Backtrace::capture().frames() {
        println!("0x{:x}", frame.program_counter());
    }
    println!("Resetting");

    esp_hal::system::software_reset()
}
