//! HID++ 2.0 transport and device logic for the MX Creative Dialpad (`046d:bc00`).
//!
//! * Discovery over Bluetooth LE (`0xBC00`, usage page `0xFF43`/usage `0x0202`, index `0xFF`) and
//!   Logi Bolt (`0xC548`, usage page `0xFF00`, long-report usage `0x0002`, indices `1..=6`).
//! * Feature indices are resolved at runtime through `IRoot` (`0x0000`).
//! * `0x1B04` diverts the four buttons, `0x4610` reports the roller/large dial, and unsolicited
//!   `0x1D4B` notifications (wake/reconnect) trigger a full re-apply.
//! * Only the instance in the local session (at the physical keyboard and screen) talks to the
//!   device; instances in remote or disconnected sessions release it so they don't steal or
//!   corrupt each other's replies.

use std::collections::VecDeque;
use std::ffi::CString;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use hidapi::{HidApi, HidDevice};

use crate::actions::Engine;
use crate::config::Config;

pub const LOGI_VID: u16 = 0x046D;
pub const PID_BLE: u16 = 0xBC00;
pub const PID_BOLT: u16 = 0xC548;
const BLE_USAGE_PAGE: u16 = 0xFF43;
const BLE_USAGE: u16 = 0x0202;
const BOLT_USAGE_PAGE: u16 = 0xFF00;
const BOLT_USAGE_SHORT: u16 = 0x0001;
const BOLT_USAGE_LONG: u16 = 0x0002;
const BLE_DEV_IDX: u8 = 0xFF;
const BOLT_DEV_INDICES: std::ops::RangeInclusive<u8> = 1..=6;

const REPORT_SHORT: u8 = 0x10;
const REPORT_LONG: u8 = 0x11;
const LONG_LEN: usize = 20;
/// Non-zero software id so our replies are distinguishable from notifications (`sw_id == 0`).
pub const SW_ID: u8 = 0x0A;
const HIDPP20_ERROR: u8 = 0xFF;
const HIDPP10_ERROR: u8 = 0x8F;
const HIDPP10_DEVICE_CONNECTION: u8 = 0x41;

/// `IRoot` (feature `0x0000`) always lives at feature index 0.
const IROOT_INDEX: u8 = 0x00;
pub const FEAT_REPROG_V4: u16 = 0x1B04;
pub const FEAT_DIAL: u16 = 0x4610;
pub const FEAT_WIRELESS_STATUS: u16 = 0x1D4B;

pub const CID_BACK: u16 = 0x0053;
pub const CID_FORWARD: u16 = 0x0056;
pub const CID_BUTTON_6: u16 = 0x0059;
pub const CID_BUTTON_7: u16 = 0x005A;
pub const BUTTON_CIDS: [u16; 4] = [CID_BACK, CID_FORWARD, CID_BUTTON_6, CID_BUTTON_7];

pub const DIAL_ROLLER: u8 = 0;
pub const DIAL_LARGE: u8 = 1;

// BLE links stretch their latency when idle, so replies can take well over half a second.
const REQUEST_TIMEOUT: Duration = Duration::from_millis(1500);
const PROBE_TIMEOUT: Duration = Duration::from_millis(1000);
const CLEANUP_TIMEOUT: Duration = Duration::from_millis(600);
const IDLE_READ_MS: i32 = 200;
const RETRY_DISCOVERY: Duration = Duration::from_secs(3);
const SLEEP_PROBE_INTERVAL: Duration = Duration::from_secs(5);
const REDISCOVER_WHILE_ASLEEP: Duration = Duration::from_secs(30);
const SESSION_CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// Gives an instance in the session being switched away from time to release the device.
const SESSION_TAKEOVER_DELAY: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Bolt,
    Ble,
}

impl Transport {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bolt => "Bolt",
            Self::Ble => "BLE",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Searching,
    Connected(Transport),
    Sleeping(Transport),
    Disconnected,
    /// This copy runs in a Remote Desktop session and leaves the device to the local one.
    RemoteSession,
    /// This copy runs in a switched-out or disconnected session and leaves the device alone.
    OtherSession,
}

impl Status {
    pub fn label(self) -> String {
        match self {
            Self::Searching => "Searching…".into(),
            Self::Connected(t) => format!("Connected ({})", t.label()),
            Self::Sleeping(_) | Self::Disconnected => "Sleeping / Disconnected".into(),
            Self::RemoteSession => "Inactive for remote sessions".into(),
            Self::OtherSession => "Controlled by another session".into(),
        }
    }

    /// Whether another session owns the dialpad, so this copy's settings shouldn't be edited.
    pub fn is_yielded(self) -> bool {
        matches!(self, Self::RemoteSession | Self::OtherSession)
    }
}

/// Commands from the UI thread to the HID worker.
pub enum Command {
    SetConfig(Box<Config>),
    SetPaused(bool),
    Quit,
}

#[derive(Debug)]
pub enum HidppError {
    Timeout,
    /// HID++ 2.0 error (`resp[2] == 0xFF`).
    Feature(u8),
    /// HID++ 1.0 error (`resp[2] == 0x8F`), e.g. the device behind the receiver is offline.
    Receiver(u8),
    Io(String),
}

impl std::fmt::Display for HidppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "timed out"),
            Self::Feature(c) => write!(f, "HID++ 2.0 error {c:#04x}"),
            Self::Receiver(c) => write!(f, "HID++ 1.0 error {c:#04x}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pure protocol helpers
// ---------------------------------------------------------------------------------------------

pub fn build_long(dev_idx: u8, feat_idx: u8, func: u8, params: &[u8]) -> [u8; LONG_LEN] {
    let mut buf = [0u8; LONG_LEN];
    buf[0] = REPORT_LONG;
    buf[1] = dev_idx;
    buf[2] = feat_idx;
    buf[3] = (func << 4) | SW_ID;
    let n = params.len().min(LONG_LEN - 4);
    buf[4..4 + n].copy_from_slice(&params[..n]);
    buf
}

/// How an incoming report relates to an outstanding request.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply<'a> {
    Ok(&'a [u8]),
    Err(u8, bool),
    Unrelated,
}

/// Matches `report` against a request to `feat_idx`/`func` on `dev_idx`.
/// `Err(code, true)` is a HID++ 2.0 error, `Err(code, false)` a HID++ 1.0 error.
pub fn match_reply(report: &[u8], dev_idx: u8, feat_idx: u8, func: u8) -> Reply<'_> {
    if report.len() < 6 || !matches!(report[0], REPORT_SHORT | REPORT_LONG) || report[1] != dev_idx
    {
        return Reply::Unrelated;
    }
    let fn_sw = (func << 4) | SW_ID;
    match report[2] {
        HIDPP20_ERROR if report[3] == feat_idx && report[4] == fn_sw => Reply::Err(report[5], true),
        HIDPP10_ERROR if report[3] == feat_idx && report[4] == fn_sw => {
            Reply::Err(report[5], false)
        }
        f if f == feat_idx && report[3] == fn_sw => Reply::Ok(&report[4..]),
        _ => Reply::Unrelated,
    }
}

/// Extracts the up-to-4 pressed CIDs of a `divertedButtonsEvent` payload (starting at byte 4).
pub fn pressed_cids(params: &[u8]) -> Vec<u16> {
    params
        .as_chunks::<2>()
        .0
        .iter()
        .take(4)
        .map(|c| u16::from_be_bytes(*c))
        .filter(|&cid| cid != 0)
        .collect()
}

/// Tracks diverted-button state so `divertedButtonsEvent` snapshots become down/up edges.
#[derive(Default)]
pub struct ButtonTracker {
    pressed: Vec<u16>,
}

impl ButtonTracker {
    /// Returns `(cid, is_down)` edges, releases first.
    pub fn update(&mut self, now: &[u16]) -> Vec<(u16, bool)> {
        let mut edges: Vec<(u16, bool)> = self
            .pressed
            .iter()
            .filter(|c| !now.contains(c))
            .map(|&c| (c, false))
            .collect();
        edges.extend(
            now.iter()
                .filter(|c| !self.pressed.contains(c))
                .map(|&c| (c, true)),
        );
        self.pressed = now.to_vec();
        edges
    }

    pub fn clear(&mut self) {
        self.pressed.clear();
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Unsolicited traffic that suggests a device just became reachable (not an error reply).
fn is_wake_hint(r: &[u8]) -> bool {
    match (r.first(), r.get(2), r.get(3), r.get(4)) {
        (Some(&REPORT_SHORT), Some(&HIDPP10_DEVICE_CONNECTION), _, Some(flags)) => {
            flags & 0x40 == 0
        }
        (Some(&REPORT_LONG), Some(&feat), Some(&fn_sw), _) => {
            feat != HIDPP20_ERROR && feat != HIDPP10_ERROR && fn_sw & 0x0F == 0
        }
        _ => false,
    }
}

/// Whether this process runs in the session at the physical keyboard and screen (Windows calls
/// it the console session), i.e. the one the person next to the dialpad is using. Fails open so
/// a query error never disables the app.
pub fn is_local_session() -> bool {
    use windows::Win32::System::RemoteDesktop::{
        ProcessIdToSessionId, WTSGetActiveConsoleSessionId,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;

    let mut own = 0u32;
    unsafe {
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut own).is_err() {
            return true;
        }
        // 0xFFFFFFFF (no session attached, e.g. mid-switch) never matches, so we yield.
        WTSGetActiveConsoleSessionId() == own
    }
}

/// Whether this process runs in a Remote Desktop session.
pub fn is_remote_session() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};
    unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 }
}

/// Status for a copy that isn't in the local session and so leaves the device alone.
fn yielded_status() -> Status {
    if is_remote_session() {
        Status::RemoteSession
    } else {
        Status::OtherSession
    }
}

fn cid_name(cid: u16) -> &'static str {
    match cid {
        CID_BACK => "Back",
        CID_FORWARD => "Forward",
        CID_BUTTON_6 => "Button 6",
        CID_BUTTON_7 => "Button 7",
        _ => "?",
    }
}

// ---------------------------------------------------------------------------------------------
// Transport
// ---------------------------------------------------------------------------------------------

struct Candidate {
    transport: Transport,
    long_path: CString,
    short_path: Option<CString>,
}

/// Key shared by all top-level collections of one HID interface, e.g.
/// `\\?\HID#VID_046D&PID_C548&MI_02&Col02#8&1a2b&0&0001#{guid}` -> `vid_046d&pid_c548&mi_02#8&1a2b&0`.
fn collection_key(path: &str) -> String {
    let lower = path.to_ascii_lowercase();
    let mut parts = lower.split('#').skip(1);
    let device = parts.next().unwrap_or_default();
    let device = match device.find("&col") {
        Some(i) => &device[..i],
        None => device,
    };
    let instance = parts.next().unwrap_or_default();
    let instance = instance.rsplit_once('&').map_or(instance, |(head, _)| head);
    format!("{device}#{instance}")
}

fn candidates(api: &HidApi) -> Vec<Candidate> {
    let logi: Vec<_> = api
        .device_list()
        .filter(|d| d.vendor_id() == LOGI_VID)
        .collect();
    let mut out = Vec::new();

    for d in &logi {
        if d.product_id() == PID_BLE && d.usage_page() == BLE_USAGE_PAGE && d.usage() == BLE_USAGE {
            out.push(Candidate {
                transport: Transport::Ble,
                long_path: d.path().to_owned(),
                short_path: None,
            });
        }
    }

    let bolt: Vec<_> = logi
        .iter()
        .filter(|d| d.product_id() == PID_BOLT && d.usage_page() == BOLT_USAGE_PAGE)
        .collect();
    let mut longs: Vec<_> = bolt
        .iter()
        .filter(|d| d.usage() == BOLT_USAGE_LONG)
        .collect();
    if longs.is_empty() {
        longs = bolt.iter().collect();
    }
    for long in longs {
        let key = collection_key(&long.path().to_string_lossy());
        let short = bolt.iter().find(|d| {
            d.usage() == BOLT_USAGE_SHORT
                && d.path() != long.path()
                && collection_key(&d.path().to_string_lossy()) == key
        });
        out.push(Candidate {
            transport: Transport::Bolt,
            long_path: long.path().to_owned(),
            short_path: short.map(|d| d.path().to_owned()),
        });
    }
    out
}

/// An open HID++ channel: the long-report collection (read/write) plus, on Bolt, the
/// short-report collection (read-only) that carries HID++ 1.0 errors and connection notices.
struct Link {
    transport: Transport,
    long: HidDevice,
    short: Option<HidDevice>,
    pending: VecDeque<Vec<u8>>,
}

impl Link {
    fn open(api: &HidApi, c: &Candidate) -> Result<Self, HidppError> {
        let long = api
            .open_path(&c.long_path)
            .map_err(|e| HidppError::Io(e.to_string()))?;
        let short = c.short_path.as_ref().and_then(|p| match api.open_path(p) {
            Ok(d) => Some(d),
            Err(e) => {
                tracing::debug!("short HID++ collection unavailable: {e}");
                None
            }
        });
        Ok(Self {
            transport: c.transport,
            long,
            short,
            pending: VecDeque::new(),
        })
    }

    /// Reads the next report from either collection, waiting up to `timeout_ms`.
    fn read(&mut self, timeout_ms: i32) -> Result<Option<Vec<u8>>, HidppError> {
        if let Some(r) = self.pending.pop_front() {
            return Ok(Some(r));
        }
        let deadline = Instant::now() + Duration::from_millis(timeout_ms.max(0) as u64);
        let mut buf = [0u8; 64];
        loop {
            if let Some(short) = &self.short {
                match short.read_timeout(&mut buf, 0) {
                    Ok(n) if n > 0 => return Ok(Some(buf[..n].to_vec())),
                    Ok(_) => {}
                    Err(e) => {
                        tracing::debug!("short collection read failed, dropping it: {e}");
                        self.short = None;
                    }
                }
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let slice = if self.short.is_some() {
                remaining.min(Duration::from_millis(25))
            } else {
                remaining
            };
            match self.long.read_timeout(&mut buf, slice.as_millis() as i32) {
                Ok(n) if n > 0 => return Ok(Some(buf[..n].to_vec())),
                Ok(_) => {}
                Err(e) => return Err(HidppError::Io(e.to_string())),
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }

    fn request(
        &mut self,
        dev_idx: u8,
        feat_idx: u8,
        func: u8,
        params: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, HidppError> {
        let report = build_long(dev_idx, feat_idx, func, params);
        self.long
            .write(&report)
            .map_err(|e| HidppError::Io(e.to_string()))?;
        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 64];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(HidppError::Timeout);
            }
            let mut got = None;
            if let Some(short) = &self.short
                && let Ok(n) = short.read_timeout(&mut buf, 0)
                && n > 0
            {
                got = Some(buf[..n].to_vec());
            }
            if got.is_none() {
                let slice = if self.short.is_some() {
                    remaining.min(Duration::from_millis(25))
                } else {
                    remaining
                };
                match self
                    .long
                    .read_timeout(&mut buf, slice.as_millis().max(1) as i32)
                {
                    Ok(n) if n > 0 => got = Some(buf[..n].to_vec()),
                    Ok(_) => {}
                    Err(e) => return Err(HidppError::Io(e.to_string())),
                }
            }
            let Some(r) = got else { continue };
            match match_reply(&r, dev_idx, feat_idx, func) {
                Reply::Ok(p) => return Ok(p.to_vec()),
                Reply::Err(code, true) => return Err(HidppError::Feature(code)),
                Reply::Err(code, false) => return Err(HidppError::Receiver(code)),
                Reply::Unrelated => {
                    if self.pending.len() < 64 {
                        self.pending.push_back(r);
                    }
                }
            }
        }
    }

    /// `IRoot.getFeature`: returns the runtime index of `feature_id`, or `None` if absent.
    fn feature_index(
        &mut self,
        dev_idx: u8,
        feature_id: u16,
        timeout: Duration,
    ) -> Result<Option<u8>, HidppError> {
        let resp = self.request(dev_idx, IROOT_INDEX, 0, &feature_id.to_be_bytes(), timeout)?;
        Ok(resp.first().copied().filter(|&i| i != 0))
    }
}

// ---------------------------------------------------------------------------------------------
// Device
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct Dialpad {
    dev_idx: u8,
    reprog: Option<u8>,
    dial: u8,
    wireless_status: Option<u8>,
    /// Button CIDs reported by `0x1B04`, filtered to the four we manage.
    cids: Vec<u16>,
}

fn probe(link: &mut Link, dev_idx: u8, timeout: Duration) -> Result<Dialpad, HidppError> {
    let Some(dial) = link.feature_index(dev_idx, FEAT_DIAL, timeout)? else {
        return Err(HidppError::Feature(0x02));
    };
    let reprog = link.feature_index(dev_idx, FEAT_REPROG_V4, REQUEST_TIMEOUT)?;
    let wireless_status = link.feature_index(dev_idx, FEAT_WIRELESS_STATUS, REQUEST_TIMEOUT)?;
    let mut pad = Dialpad {
        dev_idx,
        reprog,
        dial,
        wireless_status,
        cids: BUTTON_CIDS.to_vec(),
    };
    if let Some(reprog) = reprog {
        match list_controls(link, dev_idx, reprog) {
            Ok(all) => {
                tracing::info!(
                    "0x1B04 controls: {}",
                    all.iter()
                        .map(|c| format!("{c:#06x}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                let known: Vec<u16> = BUTTON_CIDS
                    .iter()
                    .copied()
                    .filter(|c| all.contains(c))
                    .collect();
                if !known.is_empty() {
                    pad.cids = known;
                }
            }
            Err(e) => tracing::warn!("cannot enumerate 0x1B04 controls ({e}); assuming defaults"),
        }
    }
    Ok(pad)
}

fn list_controls(link: &mut Link, dev_idx: u8, reprog: u8) -> Result<Vec<u16>, HidppError> {
    let count = link.request(dev_idx, reprog, 0, &[], REQUEST_TIMEOUT)?[0];
    (0..count)
        .map(|i| {
            let info = link.request(dev_idx, reprog, 1, &[i], REQUEST_TIMEOUT)?;
            Ok(u16::from_be_bytes([info[0], info[1]]))
        })
        .collect()
}

fn find_dialpad(link: &mut Link) -> Option<Dialpad> {
    let indices: Vec<u8> = match link.transport {
        Transport::Ble => vec![BLE_DEV_IDX],
        Transport::Bolt => BOLT_DEV_INDICES.collect(),
    };
    for idx in indices {
        match probe(link, idx, PROBE_TIMEOUT) {
            Ok(pad) => return Some(pad),
            Err(e) => tracing::debug!("{} index {idx:#04x}: {e}", link.transport.label()),
        }
    }
    None
}

fn set_cid_reporting(
    link: &mut Link,
    pad: &Dialpad,
    reprog: u8,
    cid: u16,
    divert: bool,
    timeout: Duration,
) -> Result<(), HidppError> {
    // flags: bit 0 = divert, bit 1 = dvalid (divert field is valid); remap = 0x0000.
    let flags = if divert { 0x03 } else { 0x02 };
    let [hi, lo] = cid.to_be_bytes();
    link.request(
        pad.dev_idx,
        reprog,
        3,
        &[hi, lo, flags, 0x00, 0x00],
        timeout,
    )
    .map(|_| ())
}

fn set_dial_reporting(
    link: &mut Link,
    pad: &Dialpad,
    dial_id: u8,
    enable: bool,
    timeout: Duration,
) -> Result<(), HidppError> {
    link.request(pad.dev_idx, pad.dial, 3, &[dial_id, enable as u8], timeout)
        .map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------------------------

/// Output of the worker: either real actions (tray mode) or console logging (`--listen`).
pub enum Mode {
    Daemon(Box<Engine>),
    Listen,
}

pub struct Worker {
    commands: Receiver<Command>,
    on_status: Box<dyn Fn(Status) + Send>,
    mode: Mode,
    paused: bool,
    quit: bool,
    status: Option<Status>,
    buttons: ButtonTracker,
    /// CIDs currently diverted on the device (released again on quit/pause).
    diverted: Vec<u16>,
}

enum SessionEnd {
    Quit,
    Lost,
    Rediscover,
}

impl Worker {
    pub fn new(
        commands: Receiver<Command>,
        on_status: Box<dyn Fn(Status) + Send>,
        mode: Mode,
    ) -> Self {
        Self {
            commands,
            on_status,
            mode,
            paused: false,
            quit: false,
            status: None,
            buttons: ButtonTracker::default(),
            diverted: Vec::new(),
        }
    }

    fn listen(&self) -> bool {
        matches!(self.mode, Mode::Listen)
    }

    /// Prints `--listen` output; in tray mode the same lines only go to the debug log.
    fn report(&self, line: String) {
        if self.listen() {
            println!("{line}");
            tracing::info!("{line}");
        } else {
            tracing::debug!("{line}");
        }
    }

    fn set_status(&mut self, status: Status) {
        if self.status != Some(status) {
            self.status = Some(status);
            self.report(format!("[status] {}", status.label()));
            (self.on_status)(status);
        }
    }

    fn engine(&mut self) -> Option<&mut Engine> {
        match &mut self.mode {
            Mode::Daemon(e) => Some(e),
            Mode::Listen => None,
        }
    }

    fn wanted_diversions(&self) -> Vec<u16> {
        match &self.mode {
            _ if self.paused => Vec::new(),
            Mode::Listen => BUTTON_CIDS.to_vec(),
            Mode::Daemon(e) => e.config().diverted_cids(),
        }
    }

    fn handle_command(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::SetConfig(cfg) => {
                if let Some(e) = self.engine() {
                    e.set_config(*cfg);
                }
                tracing::info!("configuration reloaded");
                true
            }
            Command::SetPaused(p) => {
                self.paused = p;
                if let Some(e) = self.engine() {
                    e.release_all();
                }
                tracing::info!("remapping {}", if p { "paused" } else { "resumed" });
                true
            }
            Command::Quit => {
                self.quit = true;
                false
            }
        }
    }

    /// Drains pending commands; returns `true` if anything changed the desired device state.
    fn drain_commands(&mut self) -> bool {
        let mut changed = false;
        while let Ok(cmd) = self.commands.try_recv() {
            changed |= self.handle_command(cmd);
        }
        changed
    }

    /// Waits up to `dur` while still handling commands.
    fn idle(&mut self, dur: Duration) {
        let deadline = Instant::now() + dur;
        while !self.quit {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match self.commands.recv_timeout(remaining) {
                Ok(cmd) => {
                    self.handle_command(cmd);
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => self.quit = true,
            }
        }
    }

    /// Blocks (while still handling commands) until this process runs in the local session, so
    /// copies in remote or disconnected sessions don't compete for the device.
    fn wait_for_local_session(&mut self) {
        if is_local_session() {
            return;
        }
        tracing::info!("not the local session; leaving the dialpad to it");
        while !self.quit && !is_local_session() {
            // A switched-out session can later be reconnected over Remote Desktop, and vice versa.
            self.set_status(yielded_status());
            self.idle(SESSION_CHECK_INTERVAL);
        }
        if !self.quit {
            tracing::info!("now the local session; taking over the dialpad");
            self.set_status(Status::Searching);
            self.idle(SESSION_TAKEOVER_DELAY);
        }
    }

    pub fn run(mut self) {
        self.set_status(Status::Searching);
        let mut api: Option<HidApi> = None;
        while !self.quit {
            self.drain_commands();
            self.wait_for_local_session();
            if self.quit {
                break;
            }
            let refreshed = match api.as_mut() {
                Some(a) => a.refresh_devices().map_err(|e| e.to_string()),
                None => HidApi::new()
                    .map(|a| api = Some(a))
                    .map_err(|e| e.to_string()),
            };
            if let Err(e) = refreshed {
                tracing::warn!("hidapi: {e}");
                api = None;
                self.set_status(Status::Disconnected);
                self.idle(RETRY_DISCOVERY);
                continue;
            }
            let hid = api.as_ref().unwrap();

            let mut fallback: Option<Link> = None;
            let mut found = None;
            for c in candidates(hid) {
                match Link::open(hid, &c) {
                    Ok(mut link) => {
                        if let Some(pad) = find_dialpad(&mut link) {
                            found = Some((link, pad));
                            break;
                        }
                        if fallback.is_none() {
                            fallback = Some(link);
                        }
                    }
                    Err(e) => tracing::warn!("cannot open {:?} HID++ interface: {e}", c.transport),
                }
            }

            let end = match (found, fallback) {
                (Some((link, pad)), _) => self.session(link, Some(pad)),
                (None, Some(link)) => self.session(link, None),
                (None, None) => {
                    self.set_status(Status::Disconnected);
                    self.idle(RETRY_DISCOVERY);
                    continue;
                }
            };
            if let SessionEnd::Lost = end {
                self.set_status(Status::Disconnected);
                self.idle(Duration::from_secs(1));
            }
        }
        if let Some(e) = self.engine() {
            e.release_all();
        }
        tracing::info!("HID worker stopped");
    }

    /// Pushes the desired diversion + dial-reporting state to the device.
    fn apply(&mut self, link: &mut Link, pad: &Dialpad) -> Result<(), HidppError> {
        self.buttons.clear();
        if let Some(e) = self.engine() {
            e.release_all();
        }
        let wanted = self.wanted_diversions();
        let dials_on = !self.paused;
        if let Some(reprog) = pad.reprog {
            for &cid in &pad.cids {
                let divert = wanted.contains(&cid);
                set_cid_reporting(link, pad, reprog, cid, divert, REQUEST_TIMEOUT)?;
            }
            self.diverted = wanted
                .into_iter()
                .filter(|c| pad.cids.contains(c))
                .collect();
        } else {
            tracing::warn!("device lacks 0x1B04; buttons cannot be remapped");
        }
        for dial_id in [DIAL_ROLLER, DIAL_LARGE] {
            set_dial_reporting(link, pad, dial_id, dials_on, REQUEST_TIMEOUT)?;
        }
        tracing::info!(
            "applied: diverted [{}], dial reporting {}",
            self.diverted
                .iter()
                .map(|c| format!("{c:#06x}"))
                .collect::<Vec<_>>()
                .join(", "),
            if dials_on { "on" } else { "off" }
        );
        Ok(())
    }

    /// Best-effort release on quit; stops at the first timeout since the device is likely asleep.
    fn cleanup(&mut self, link: &mut Link, pad: &Dialpad) {
        let result = (|| {
            if let Some(reprog) = pad.reprog {
                for cid in std::mem::take(&mut self.diverted) {
                    set_cid_reporting(link, pad, reprog, cid, false, CLEANUP_TIMEOUT)?;
                }
            }
            for dial_id in [DIAL_ROLLER, DIAL_LARGE] {
                set_dial_reporting(link, pad, dial_id, false, CLEANUP_TIMEOUT)?;
            }
            Ok::<_, HidppError>(())
        })();
        match result {
            Ok(()) => tracing::info!("released diversions and disabled dial reporting"),
            Err(e) => tracing::warn!("cleanup incomplete (device asleep or gone?): {e}"),
        }
    }

    fn try_apply(&mut self, link: &mut Link, pad: &Dialpad) -> bool {
        match self.apply(link, pad) {
            Ok(()) => {
                self.set_status(Status::Connected(link.transport));
                true
            }
            Err(HidppError::Io(e)) => {
                tracing::warn!("write failed: {e}");
                self.set_status(Status::Sleeping(link.transport));
                false
            }
            Err(e) => {
                tracing::info!("device not responding ({e}); waiting for wake-up");
                self.set_status(Status::Sleeping(link.transport));
                false
            }
        }
    }

    fn session(&mut self, mut link: Link, mut pad: Option<Dialpad>) -> SessionEnd {
        let transport = link.transport;
        let mut awake = false;
        match pad.clone() {
            Some(p) => {
                self.report(format!(
                    "[status] found MX Creative Dialpad via {} (device index {:#04x}); features: 0x4610@{}, 0x1B04@{}, 0x1D4B@{}",
                    transport.label(),
                    p.dev_idx,
                    p.dial,
                    p.reprog.map_or("-".into(), |i| i.to_string()),
                    p.wireless_status.map_or("-".into(), |i| i.to_string()),
                ));
                awake = self.try_apply(&mut link, &p);
            }
            None => {
                tracing::info!(
                    "{} interface open, dialpad not reachable yet",
                    transport.label()
                );
                self.set_status(Status::Sleeping(transport));
            }
        }
        let started = Instant::now();
        let mut last_probe = Instant::now();
        let mut last_session_check = Instant::now();

        loop {
            let changed = self.drain_commands();
            if self.quit {
                if let Some(p) = pad.clone() {
                    self.cleanup(&mut link, &p);
                }
                return SessionEnd::Quit;
            }
            if last_session_check.elapsed() >= SESSION_CHECK_INTERVAL {
                last_session_check = Instant::now();
                if !is_local_session() {
                    tracing::info!("no longer the local session; releasing the dialpad");
                    self.buttons.clear();
                    if let Some(e) = self.engine() {
                        e.release_all();
                    }
                    if let Some(p) = pad.clone() {
                        self.cleanup(&mut link, &p);
                    }
                    return SessionEnd::Rediscover;
                }
            }
            if changed && let Some(p) = pad.clone() {
                awake = self.try_apply(&mut link, &p);
            }

            let report = match link.read(IDLE_READ_MS) {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("{} link lost: {e}", transport.label());
                    self.buttons.clear();
                    if let Some(e) = self.engine() {
                        e.release_all();
                    }
                    return SessionEnd::Lost;
                }
            };

            if let Some(r) = report {
                match pad.clone() {
                    Some(p) if r.get(1) == Some(&p.dev_idx) => match self.handle_report(&p, &r) {
                        Some(true) => awake = self.try_apply(&mut link, &p),
                        Some(false) => {
                            awake = false;
                            self.set_status(Status::Sleeping(transport));
                        }
                        // Any other traffic from a sleeping device means it woke up.
                        None if !awake => awake = self.try_apply(&mut link, &p),
                        None => {}
                    },
                    Some(_) => {}
                    None => {
                        // A notification from a Bolt slot: probe it right away.
                        if is_wake_hint(&r)
                            && let Some(&idx) = r.get(1)
                            && BOLT_DEV_INDICES.contains(&idx)
                            && let Ok(p) = probe(&mut link, idx, PROBE_TIMEOUT)
                        {
                            self.report(format!("[status] dialpad appeared at index {idx:#04x}"));
                            awake = self.try_apply(&mut link, &p);
                            pad = Some(p);
                        }
                    }
                }
            }

            if !awake && last_probe.elapsed() >= SLEEP_PROBE_INTERVAL {
                last_probe = Instant::now();
                match pad.clone() {
                    Some(p) => {
                        if link
                            .feature_index(p.dev_idx, FEAT_DIAL, PROBE_TIMEOUT)
                            .is_ok()
                        {
                            awake = self.try_apply(&mut link, &p);
                        }
                    }
                    None => {
                        if let Some(p) = find_dialpad(&mut link) {
                            awake = self.try_apply(&mut link, &p);
                            pad = Some(p);
                        } else if started.elapsed() >= REDISCOVER_WHILE_ASLEEP {
                            return SessionEnd::Rediscover;
                        }
                    }
                }
            }
        }
    }

    /// Handles one report from our device. Returns `Some(true)` to re-apply (wake/reconnect),
    /// `Some(false)` when the link went to sleep, `None` otherwise.
    fn handle_report(&mut self, pad: &Dialpad, r: &[u8]) -> Option<bool> {
        if r.len() < 4 {
            return None;
        }
        let (feat, fn_sw) = (r[2], r[3]);

        if r[0] == REPORT_SHORT && feat == HIDPP10_DEVICE_CONNECTION {
            let link_down = r.get(4).is_some_and(|b| b & 0x40 != 0);
            self.report(format!(
                "[status] receiver connection notice: link {} ({})",
                if link_down { "lost" } else { "established" },
                hex(r)
            ));
            self.buttons.clear();
            return Some(!link_down);
        }
        // Only unsolicited notifications (sw_id 0) from here on.
        if fn_sw & 0x0F != 0 || r.len() < 6 {
            return None;
        }
        let event = fn_sw >> 4;

        if Some(feat) == pad.wireless_status {
            self.report(format!(
                "[status] 0x1D4B wireless status event {event}: {} -> re-applying",
                hex(&r[4..])
            ));
            return Some(true);
        }

        if Some(feat) == pad.reprog {
            if event == 0 {
                let now = pressed_cids(&r[4..12.min(r.len())]);
                for (cid, down) in self.buttons.update(&now) {
                    self.report(format!(
                        "[button] {cid:#06x} ({}) {}",
                        cid_name(cid),
                        if down { "down" } else { "up" }
                    ));
                    if !self.paused
                        && let Some(e) = self.engine()
                    {
                        e.on_button(cid, down);
                    }
                }
            }
            return None;
        }

        if feat == pad.dial {
            let (dial_id, delta) = (r[4], r[5] as i8);
            if event == 0 && (dial_id == DIAL_ROLLER || dial_id == DIAL_LARGE) && delta != 0 {
                let tag = if dial_id == DIAL_ROLLER {
                    "roller"
                } else {
                    "dial"
                };
                self.report(format!("[{tag}] delta {delta:+}"));
                if !self.paused
                    && let Some(e) = self.engine()
                {
                    e.on_dial(dial_id, delta);
                }
            } else {
                let line = format!("[4610] unexpected event {event}: {}", hex(&r[4..]));
                if self.listen() {
                    self.report(line);
                } else {
                    tracing::debug!("{line}");
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_replies_and_both_error_formats() {
        let req = build_long(0xFF, 0x05, 3, &[0x00, 0x53, 0x03]);
        assert_eq!(&req[..7], &[0x11, 0xFF, 0x05, 0x3A, 0x00, 0x53, 0x03]);

        let ok = [
            0x11, 0xFF, 0x05, 0x3A, 0x00, 0x53, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(match_reply(&ok, 0xFF, 0x05, 3), Reply::Ok(&ok[4..]));

        let err20 = [
            0x11, 0xFF, 0xFF, 0x05, 0x3A, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(match_reply(&err20, 0xFF, 0x05, 3), Reply::Err(0x02, true));

        let err10 = [0x10, 0x02, 0x8F, 0x00, 0x0A, 0x09, 0x00];
        assert_eq!(match_reply(&err10, 0x02, 0x00, 0), Reply::Err(0x09, false));

        // Notifications (sw_id 0) and other devices are not replies.
        let notif = [
            0x11, 0xFF, 0x05, 0x00, 0x00, 0x59, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        assert_eq!(match_reply(&notif, 0xFF, 0x05, 0), Reply::Unrelated);
        assert_eq!(match_reply(&ok, 0x01, 0x05, 3), Reply::Unrelated);
    }

    #[test]
    fn tracks_diverted_button_edges() {
        let mut t = ButtonTracker::default();
        let press = pressed_cids(&[0x00, 0x59, 0, 0, 0, 0, 0, 0]);
        assert_eq!(t.update(&press), vec![(0x0059, true)]);
        let both = pressed_cids(&[0x00, 0x59, 0x00, 0x5A, 0, 0, 0, 0]);
        assert_eq!(t.update(&both), vec![(0x005A, true)]);
        assert_eq!(
            t.update(&pressed_cids(&[0, 0, 0x00, 0x5A, 0, 0, 0, 0])),
            vec![(0x0059, false)]
        );
        assert_eq!(t.update(&[]), vec![(0x005A, false)]);
        t.update(&press);
        t.clear();
        assert_eq!(t.update(&press), vec![(0x0059, true)]);
    }

    #[test]
    fn pairs_bolt_collections_of_the_same_receiver_only() {
        let long = r"\\?\HID#VID_046D&PID_C548&MI_02&Col02#8&1a2b&0&0001#{4d1e55b2}";
        let short = r"\\?\HID#VID_046D&PID_C548&MI_02&Col01#8&1a2b&0&0000#{4d1e55b2}";
        let other = r"\\?\HID#VID_046D&PID_C548&MI_02&Col01#8&9f9f&0&0000#{4d1e55b2}";
        assert_eq!(collection_key(long), collection_key(short));
        assert_ne!(collection_key(long), collection_key(other));
    }
}
