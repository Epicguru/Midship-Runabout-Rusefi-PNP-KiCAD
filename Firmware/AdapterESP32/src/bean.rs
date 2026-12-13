//! Port of BeanMPX_ESP32 (fiztech-code's BeanMPX, ported to ESP32).
//!
//! One TIMG1 timer fires every 52 µs, half a BEAN bit. Ticks alternate between
//! phase A (receive) and phase B (transmit), and every RX edge resyncs the
//! timer so the next tick is an A tick.
//!
//! Bit timing has NOT been bench-verified against a real BEAN bus. Check the TX
//! waveform and RX sampling points with a scope before connecting to the car.

use core::cell::RefCell;

use critical_section::Mutex;
use esp_hal::Blocking;
use esp_hal::gpio::{
    Event, Input, InputConfig, InputPin, Io, Level, Output, OutputConfig, OutputPin,
};
use esp_hal::handler;
use esp_hal::peripherals::TIMG1;
use esp_hal::ram;
use esp_hal::time::{Duration, Instant};
use esp_hal::timer::PeriodicTimer;
use esp_hal::timer::timg::TimerGroup;

pub const MAILBOX_SIZE: usize = 8;
pub const BUFFER_SIZE: usize = 18;

/// One mailbox entry: `[len, type, frame bytes...]`. Type is `R` (received,
/// CRC good), `E` (received, CRC bad) or `T` (our own transmission, followed
/// by the response byte).
pub type Message = [u8; BUFFER_SIZE + 2];

const HALF_PERIOD_US: u64 = 52;
// The longest frame on the bus takes about 18 ms, and our own frames take about
// 25 ms with both retries. A busy state lasting longer than this is stuck.
const STUCK_TIMEOUT_MS: u64 = 50;

// Busy-state bits, as returned by `service()` when it clears a stuck driver.
pub const STUCK_LISTENING: u8 = 0x01;
pub const STUCK_TRANSMITTING: u8 = 0x02;
pub const STUCK_RECEIVE_ACK: u8 = 0x04;
pub const STUCK_TRANSMIT_ACK: u8 = 0x08;
// Allows for GPIO interrupt latency when resyncing on an edge. Tune empirically
// (try 0, 2, 4, 6, 8) until frames decode cleanly.
const EDGE_LATENCY_COMPENSATION_US: u32 = 4;

// CRC: Polynomial = 8X + 4X + X + 1
const CRC_TABLE: [u8; 256] = [
    0x00, 0x13, 0x26, 0x35, 0x4C, 0x5F, 0x6A, 0x79, 0x98, 0x8B, 0xBE, 0xAD, 0xD4, 0xC7, 0xF2, 0xE1,
    0x23, 0x30, 0x05, 0x16, 0x6F, 0x7C, 0x49, 0x5A, 0xBB, 0xA8, 0x9D, 0x8E, 0xF7, 0xE4, 0xD1, 0xC2,
    0x46, 0x55, 0x60, 0x73, 0x0A, 0x19, 0x2C, 0x3F, 0xDE, 0xCD, 0xF8, 0xEB, 0x92, 0x81, 0xB4, 0xA7,
    0x65, 0x76, 0x43, 0x50, 0x29, 0x3A, 0x0F, 0x1C, 0xFD, 0xEE, 0xDB, 0xC8, 0xB1, 0xA2, 0x97, 0x84,
    0x8C, 0x9F, 0xAA, 0xB9, 0xC0, 0xD3, 0xE6, 0xF5, 0x14, 0x07, 0x32, 0x21, 0x58, 0x4B, 0x7E, 0x6D,
    0xAF, 0xBC, 0x89, 0x9A, 0xE3, 0xF0, 0xC5, 0xD6, 0x37, 0x24, 0x11, 0x02, 0x7B, 0x68, 0x5D, 0x4E,
    0xCA, 0xD9, 0xEC, 0xFF, 0x86, 0x95, 0xA0, 0xB3, 0x52, 0x41, 0x74, 0x67, 0x1E, 0x0D, 0x38, 0x2B,
    0xE9, 0xFA, 0xCF, 0xDC, 0xA5, 0xB6, 0x83, 0x90, 0x71, 0x62, 0x57, 0x44, 0x3D, 0x2E, 0x1B, 0x08,
    0x0B, 0x18, 0x2D, 0x3E, 0x47, 0x54, 0x61, 0x72, 0x93, 0x80, 0xB5, 0xA6, 0xDF, 0xCC, 0xF9, 0xEA,
    0x28, 0x3B, 0x0E, 0x1D, 0x64, 0x77, 0x42, 0x51, 0xB0, 0xA3, 0x96, 0x85, 0xFC, 0xEF, 0xDA, 0xC9,
    0x4D, 0x5E, 0x6B, 0x78, 0x01, 0x12, 0x27, 0x34, 0xD5, 0xC6, 0xF3, 0xE0, 0x99, 0x8A, 0xBF, 0xAC,
    0x6E, 0x7D, 0x48, 0x5B, 0x22, 0x31, 0x04, 0x17, 0xF6, 0xE5, 0xD0, 0xC3, 0xBA, 0xA9, 0x9C, 0x8F,
    0x87, 0x94, 0xA1, 0xB2, 0xCB, 0xD8, 0xED, 0xFE, 0x1F, 0x0C, 0x39, 0x2A, 0x53, 0x40, 0x75, 0x66,
    0xA4, 0xB7, 0x82, 0x91, 0xE8, 0xFB, 0xCE, 0xDD, 0x3C, 0x2F, 0x1A, 0x09, 0x70, 0x63, 0x56, 0x45,
    0xC1, 0xD2, 0xE7, 0xF4, 0x8D, 0x9E, 0xAB, 0xB8, 0x59, 0x4A, 0x7F, 0x6C, 0x15, 0x06, 0x33, 0x20,
    0xE2, 0xF1, 0xC4, 0xD7, 0xAE, 0xBD, 0x88, 0x9B, 0x7A, 0x69, 0x5C, 0x4F, 0x36, 0x25, 0x10, 0x03,
];

static BEAN: Mutex<RefCell<Option<BeanMpx>>> = Mutex::new(RefCell::new(None));

fn millis() -> u64 {
    Instant::now().duration_since_epoch().as_millis()
}

fn crc(bytes: &[u8]) -> u8 {
    bytes
        .iter()
        .fold(0, |crc, &b| CRC_TABLE[(b ^ crc) as usize])
}

fn timer_alarm(enable: bool) {
    TIMG1::regs()
        .t(0)
        .config()
        .modify(|_, w| w.alarm_en().bit(enable));
}

fn timer_write(ticks: u32) {
    let t = TIMG1::regs().t(0);
    t.loadhi().write(|w| unsafe { w.load_hi().bits(0) });
    t.loadlo().write(|w| unsafe { w.load_lo().bits(ticks) });
    t.load().write(|w| unsafe { w.load().bits(1) });
    // Auto-reload restarts from the load value, so later periods must start from 0 again.
    t.loadlo().write(|w| unsafe { w.load_lo().bits(0) });
}

struct BeanMpx {
    rx: Input<'static>,
    tx: Output<'static>,
    timer: PeriodicTimer<'static, Blocking>,
    rx_prev_val: bool,
    next_is_a: bool,

    // Receive
    msg_stage: u8,
    is_listening: bool,
    receive_buffer: [u8; BUFFER_SIZE + 1],
    buffer_index: usize,
    d: u8,
    s0: u8,
    s1: u8,
    i: u16,
    msg_length: u8,

    // Transmit
    is_transmitting: bool,
    transmit_buffer: [u8; BUFFER_SIZE + 1],
    tx_buffer_index: usize,
    tx_buffer_len: usize,
    tx_s0: u8,
    tx_s1: u8,
    j: u16,
    tx_retry: u8,

    // Acknowledge
    acknowledge_did: &'static [u8],
    is_receive_ack: bool,
    rsp: u8,
    k: u16,
    is_transmit_ack: bool,
    ack: u8,
    l: u16,

    mailbox: [Message; MAILBOX_SIZE],
    mailbox_fill_level: usize,
    busy_timeout: u64,

    // When each busy state started, for spotting one that never ends.
    listening_since: u64,
    transmitting_since: u64,
    receive_ack_since: u64,
    transmit_ack_since: u64,
    // When one of our frames last finished, with any response byte.
    last_tx_done: u64,
    // Frames the cluster didn't answer with 0x40, after all retries.
    tx_failures: u32,
    // Frames received from other nodes, and when the last one ended.
    rx_frames: u32,
    rx_bad_crc: u32,
    last_rx: Option<u64>,
}

impl BeanMpx {
    fn store_received_bit(&mut self, rx_pin_val: bool, no_stuffing_bit: bool) {
        if no_stuffing_bit {
            if rx_pin_val {
                self.d |= self.i as u8;
            }
            self.i >>= 1;
            return;
        }

        if self.s0 == 5 || self.s1 == 5 {
            // skip stuffing bit
            self.i <<= 1;
        } else if rx_pin_val {
            self.d |= self.i as u8;
        }

        if rx_pin_val {
            self.s0 = self.s0.wrapping_add(1);
            self.s1 = 0;
        } else {
            self.s1 = self.s1.wrapping_add(1);
            self.s0 = 0;
        }

        self.i >>= 1;
    }

    fn store_received_byte(&mut self) {
        self.receive_buffer[self.buffer_index] = self.d;
        self.d = 0;
        self.i = 0x80;
        self.buffer_index += 1;
        if self.buffer_index > BUFFER_SIZE {
            self.buffer_index = 0;
            self.is_listening = false;
            self.msg_stage = 0;
        }
    }

    fn store_message(&mut self, msg: &[u8], msg_type: u8) {
        if self.mailbox_fill_level < MAILBOX_SIZE {
            let n = msg.len().min(BUFFER_SIZE);
            let slot = &mut self.mailbox[self.mailbox_fill_level];
            slot[0] = n as u8;
            slot[1] = msg_type;
            slot[2..2 + n].copy_from_slice(&msg[..n]);
            self.mailbox_fill_level += 1;
        }
    }

    fn get_msg(&mut self) -> Message {
        let msg = self.mailbox[0];
        self.mailbox.copy_within(1.., 0);
        if self.mailbox_fill_level > 0 {
            self.mailbox_fill_level -= 1;
        }
        msg
    }

    fn is_busy(&self) -> bool {
        self.is_listening
            || self.is_transmitting
            || self.is_receive_ack
            || self.is_transmit_ack
            || millis() - self.busy_timeout < 2
    }

    // Phase A
    fn receive(&mut self) {
        if self.is_transmitting {
            return;
        }

        if self.s0 > 7 || self.s1 > 7 {
            self.buffer_index = 0;
            self.is_listening = false;
            self.msg_stage = 0;
            self.s0 = 0;
            self.s1 = 0;
            return;
        }

        let rx_pin_val = self.rx.is_high();

        match self.msg_stage {
            0 => {
                self.store_received_bit(rx_pin_val, true);
                if self.i == 0 {
                    self.d &= 1;
                    self.store_received_byte();
                    self.msg_stage += 1;
                }
            }
            1 => {
                self.store_received_bit(rx_pin_val, false);
                if self.i == 0 {
                    self.msg_length = self.d & 0x0f;
                    if self.msg_length == 0 || self.msg_length > 13 {
                        // Impossible length, so the message is corrupt: drop it and wait for the next one.
                        self.msg_stage = 0;
                        self.is_listening = false;
                        if !self.is_transmit_ack {
                            timer_alarm(false);
                        }
                        self.buffer_index = 0;
                        return;
                    }
                    self.store_received_byte();
                    self.msg_stage += 1;
                }
            }
            2 => {
                self.store_received_bit(rx_pin_val, false);
                if self.i == 0 {
                    self.store_received_byte();
                    if self.msg_length == 1 {
                        self.msg_stage += 1;
                    } else {
                        self.msg_length = self.msg_length.wrapping_sub(1);
                    }
                }
            }
            3 => {
                self.store_received_bit(rx_pin_val, false);
                if self.i == 0 {
                    self.store_received_byte();
                    self.s0 = 0;
                    self.s1 = 0;
                    self.msg_stage += 1;
                }
            }
            4 => {
                self.store_received_bit(rx_pin_val, true);
                if self.i == 0 {
                    // CRC skips the SOF byte. A buffer that wrapped mid-frame counts as bad.
                    let crc_ok = self
                        .receive_buffer
                        .get(1..self.buffer_index)
                        .is_some_and(|bytes| crc(bytes) == 0);
                    self.ack = if crc_ok { 0x40 } else { 0x80 };
                    if self.d == 0x7E && self.acknowledge_did.contains(&self.receive_buffer[2]) {
                        self.is_transmit_ack = true;
                        self.transmit_ack_since = millis();
                    }
                    self.store_received_byte();
                    self.msg_stage += 1;
                }
            }
            5 => {
                self.store_received_bit(rx_pin_val, true);
                if self.i == 0 || (self.i & 0x1f) > 0 {
                    self.store_received_byte();
                    // An edge can make two phase A ticks run back to back, so this
                    // can finish before our acknowledgement has gone out. Stopping
                    // the timer then would leave is_transmit_ack set and the TX pin
                    // possibly high, holding the bus with no edges to restart it.
                    if !self.is_transmit_ack {
                        timer_alarm(false);
                    }
                    self.msg_stage = 0;
                    self.is_listening = false;
                    self.busy_timeout = millis();
                    let msg_type = if self.ack == 0x40 { b'R' } else { b'E' };
                    self.rx_frames = self.rx_frames.wrapping_add(1);
                    if msg_type == b'E' {
                        self.rx_bad_crc = self.rx_bad_crc.wrapping_add(1);
                    }
                    self.last_rx = Some(self.busy_timeout);
                    let buffer = self.receive_buffer;
                    self.store_message(&buffer[..self.buffer_index], msg_type);
                    self.buffer_index = 0;
                }
            }
            _ => {}
        }
    }

    // Phase A
    fn receive_acknowledge(&mut self) {
        if !self.is_receive_ack {
            return;
        }

        // The receiver answers 0,1,0 (0x40) for "received OK".
        if self.rx.is_high() {
            self.rsp |= self.k as u8;
        }
        self.k >>= 1;

        if self.k == 0 {
            self.k = 0x80;
            self.transmit_buffer[self.tx_buffer_index] = self.rsp;
            let buffer = self.transmit_buffer;
            self.store_message(&buffer[..self.tx_buffer_index + 1], b'T');

            if self.rsp != 0x40 && self.tx_retry > 0 {
                self.tx_buffer_index = 0;
                self.j = 1;
                self.tx_retry -= 1;
            } else {
                if self.rsp != 0x40 {
                    self.tx_failures = self.tx_failures.wrapping_add(1);
                }
                self.tx_buffer_len = 0;
                self.tx_retry = 2;
                self.last_tx_done = millis();
            }
            self.is_receive_ack = false;
            self.busy_timeout = millis();
            self.rsp = 0;
        }
    }

    // Phase B
    fn transmit(&mut self) {
        if self.tx_buffer_index >= self.tx_buffer_len {
            if self.tx_buffer_len > 1 {
                if !self.is_receive_ack {
                    self.receive_ack_since = millis();
                }
                self.is_receive_ack = true;
            } else if self.is_transmitting {
                self.is_transmitting = false;
                self.busy_timeout = millis();
                if !self.is_listening {
                    timer_alarm(false);
                }
                self.tx.set_low();
            }
            return;
        }

        self.is_transmitting = true;
        let mut tx_pin_val = (self.transmit_buffer[self.tx_buffer_index] as u16 & self.j) != 0;

        if self.tx_buffer_index < self.tx_buffer_len - 1 && (self.tx_s0 == 5 || self.tx_s1 == 5) {
            // stuffing bit
            self.j <<= 1;
            tx_pin_val = self.tx_s0 != 5;
        }
        self.tx.set_level(Level::from(tx_pin_val));

        if tx_pin_val {
            self.tx_s0 = self.tx_s0.wrapping_add(1);
            self.tx_s1 = 0;
        } else {
            self.tx_s1 = self.tx_s1.wrapping_add(1);
            self.tx_s0 = 0;
        }

        self.j >>= 1;
        if self.j == 0 {
            self.j = 0x80;
            self.tx_buffer_index += 1;
        }
    }

    // Phase B
    fn transmit_acknowledge(&mut self) {
        if !self.is_transmit_ack {
            return;
        }

        self.tx
            .set_level(Level::from((self.ack as u16 & self.l) != 0));

        self.l >>= 1;
        if self.l == 0 || (self.l & 0x1f) > 0 {
            self.is_transmit_ack = false;
            self.busy_timeout = millis();
            self.l = 0x80;
            self.tx.set_low();
            // The receive side left the timer running for us (see stage 5).
            if !self.is_listening && !self.is_transmitting {
                timer_alarm(false);
            }
        }
    }

    fn on_timer(&mut self) {
        self.timer.clear_interrupt();
        if self.next_is_a {
            self.receive();
            self.receive_acknowledge();
            self.next_is_a = false;
        } else {
            self.transmit();
            self.transmit_acknowledge();
            self.next_is_a = true;
        }
    }

    fn on_edge(&mut self) {
        let rx_pin_val = self.rx.is_high();

        if !self.is_listening && rx_pin_val && !self.is_transmitting {
            self.msg_stage = 0;
            self.i = 1;
            self.d = 0;
            self.s0 = 0;
            self.s1 = 0;
            self.buffer_index = 0;
            self.receive_buffer = [0; BUFFER_SIZE + 1];
            self.is_listening = true;
            self.listening_since = millis();
            timer_alarm(true);
        }

        if rx_pin_val != self.rx_prev_val {
            self.rx_prev_val = rx_pin_val;
            timer_write(EDGE_LATENCY_COMPENSATION_US);
            self.next_is_a = true;
        }
    }

    fn send_msg(&mut self, data: &[u8]) {
        let n = data.len();
        self.tx_s0 = 0;
        self.tx_s1 = 0;

        let frame = &mut self.transmit_buffer;
        frame[0] = 1; // SOF
        frame[1] = 0x20 + n as u8; // PRI ML
        frame[2..2 + n].copy_from_slice(data);
        frame[2 + n] = crc(&frame[1..2 + n]);
        frame[3 + n] = 0x7e; // EOF

        self.tx_buffer_len = n + 4;
        self.tx_buffer_index = 0;
        // Claim the bus now. Until the first timer tick sets this, is_busy() is
        // false, so a second send_msg() straight after this one replaced the
        // frame before any of it went out.
        self.is_transmitting = true;
        self.transmitting_since = millis();
        self.tx_retry = 2;
        self.j = 1;
        timer_write(0);
        self.next_is_a = true;
        timer_alarm(true);
    }

    /// Bits for each busy state that has lasted longer than STUCK_TIMEOUT_MS.
    fn stuck_flags(&self, now: u64) -> u8 {
        let stuck = |busy: bool, since: u64| busy && now.saturating_sub(since) > STUCK_TIMEOUT_MS;
        let mut flags = 0;
        if stuck(self.is_listening, self.listening_since) {
            flags |= STUCK_LISTENING;
        }
        if stuck(self.is_transmitting, self.transmitting_since) {
            flags |= STUCK_TRANSMITTING;
        }
        if stuck(self.is_receive_ack, self.receive_ack_since) {
            flags |= STUCK_RECEIVE_ACK;
        }
        if stuck(self.is_transmit_ack, self.transmit_ack_since) {
            flags |= STUCK_TRANSMIT_ACK;
        }
        flags
    }

    /// Drops whatever was in progress and goes back to idle with the bus released.
    fn reset_to_idle(&mut self) {
        timer_alarm(false);
        self.tx.set_low();
        self.next_is_a = true;
        self.rx_prev_val = self.rx.is_high();

        self.msg_stage = 0;
        self.is_listening = false;
        self.buffer_index = 0;
        self.d = 0;
        self.s0 = 0;
        self.s1 = 0;
        self.i = 1;

        self.is_transmitting = false;
        self.tx_buffer_index = 0;
        self.tx_buffer_len = 0;
        self.tx_s0 = 0;
        self.tx_s1 = 0;
        self.j = 0x80;
        self.tx_retry = 2;

        self.is_receive_ack = false;
        self.rsp = 0;
        self.k = 0x80;
        self.is_transmit_ack = false;
        self.l = 0x80;

        self.busy_timeout = millis();
    }
}

#[handler]
#[ram]
fn timer_isr() {
    critical_section::with(|cs| {
        if let Some(bean) = BEAN.borrow_ref_mut(cs).as_mut() {
            bean.on_timer();
        }
    });
}

#[handler]
#[ram]
fn edge_isr() {
    critical_section::with(|cs| {
        if let Some(bean) = BEAN.borrow_ref_mut(cs).as_mut()
            && bean.rx.is_interrupt_set()
        {
            bean.rx.clear_interrupt();
            bean.on_edge();
        }
    });
}

fn with<R>(f: impl FnOnce(&mut BeanMpx) -> R) -> R {
    critical_section::with(|cs| {
        f(BEAN
            .borrow_ref_mut(cs)
            .as_mut()
            .expect("bean::begin not called"))
    })
}

pub fn begin(
    rx: impl InputPin + 'static,
    tx: impl OutputPin + 'static,
    timg: TIMG1<'static>,
    io: &mut Io,
) {
    let mut rx = Input::new(rx, InputConfig::default());
    let tx = Output::new(tx, Level::Low, OutputConfig::default());

    let timg = TimerGroup::new(timg);
    let mut timer = PeriodicTimer::new(timg.timer0);
    // APB is 80 MHz, so this gives 1 µs ticks.
    TIMG1::regs()
        .t(0)
        .config()
        .modify(|_, w| unsafe { w.divider().bits(80) });
    timer.set_interrupt_handler(timer_isr);
    timer.start(Duration::from_micros(HALF_PERIOD_US)).unwrap();
    // Left off until a frame starts or we send one.
    timer_alarm(false);
    timer.listen();

    io.set_interrupt_handler(edge_isr);

    critical_section::with(|cs| {
        rx.listen(Event::AnyEdge);
        BEAN.replace(
            cs,
            Some(BeanMpx {
                rx,
                tx,
                timer,
                rx_prev_val: false,
                next_is_a: true,
                msg_stage: 0,
                is_listening: false,
                receive_buffer: [0; BUFFER_SIZE + 1],
                buffer_index: 0,
                d: 0,
                s0: 0,
                s1: 0,
                i: 1,
                msg_length: 0,
                is_transmitting: false,
                transmit_buffer: [0; BUFFER_SIZE + 1],
                tx_buffer_index: 0,
                tx_buffer_len: 0,
                tx_s0: 0,
                tx_s1: 0,
                j: 0x80,
                tx_retry: 2,
                acknowledge_did: &[],
                is_receive_ack: false,
                rsp: 0,
                k: 0x80,
                is_transmit_ack: false,
                ack: 0x40,
                l: 0x80,
                mailbox: [[0; BUFFER_SIZE + 2]; MAILBOX_SIZE],
                mailbox_fill_level: 0,
                busy_timeout: 0,
                listening_since: 0,
                transmitting_since: 0,
                receive_ack_since: 0,
                transmit_ack_since: 0,
                last_tx_done: millis(),
                tx_failures: 0,
                rx_frames: 0,
                rx_bad_crc: 0,
                last_rx: None,
            }),
        );
    });
}

/// Destination IDs we acknowledge frames for.
pub fn ack_msg(destination_ids: &'static [u8]) {
    with(|b| b.acknowledge_did = destination_ids);
}

/// Call from the main loop. If a busy state has lasted far longer than any
/// frame can, resets the driver to idle and returns which states were stuck.
pub fn service() -> Option<u8> {
    with(|b| {
        let flags = b.stuck_flags(millis());
        if flags != 0 {
            b.reset_to_idle();
            Some(flags)
        } else {
            None
        }
    })
}

/// Milliseconds since one of our frames last finished sending, with any response.
pub fn ms_since_tx_done() -> u64 {
    with(|b| millis().saturating_sub(b.last_tx_done))
}

/// Frames the cluster didn't acknowledge, after all retries.
pub fn tx_failures() -> u32 {
    with(|b| b.tx_failures)
}

pub struct RxStats {
    /// Frames received from other nodes, bad CRC included.
    pub frames: u32,
    pub bad_crc: u32,
    /// Milliseconds since the last one, or None if none has arrived yet.
    pub ms_since_last: Option<u64>,
}

/// What we've heard from the other nodes on the bus. If they go quiet while we
/// are also stuck, the whole bus is jammed, not just our side of it.
pub fn rx_stats() -> RxStats {
    with(|b| RxStats {
        frames: b.rx_frames,
        bad_crc: b.rx_bad_crc,
        ms_since_last: b.last_rx.map(|t| millis().saturating_sub(t)),
    })
}

pub fn is_busy() -> bool {
    with(|b| b.is_busy())
}

pub fn available() -> usize {
    with(|b| b.mailbox_fill_level)
}

pub fn get_msg() -> Message {
    with(|b| b.get_msg())
}

/// Sends `data` if the bus is idle, checking and claiming it in one step so a
/// frame can't start arriving in between. Returns whether it was sent.
pub fn send_if_idle(data: &[u8]) -> bool {
    with(|b| {
        if b.is_busy() {
            false
        } else {
            b.send_msg(data);
            true
        }
    })
}
