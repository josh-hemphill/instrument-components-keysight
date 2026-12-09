//! Qualified normal-mode 3585B Trace A acquisition. Display samples are peak bins.
use super::*;
use std::time::Duration;
#[derive(Clone, Debug, PartialEq)]
struct Metadata {
    start: f64,
    stop: f64,
    rbw: f64,
    vbw: f64,
    reference: f64,
    division: f64,
    range: f64,
    sweep_seconds: f64,
    sweep_ticks: i64,
    sweep_resolution_ticks: i64,
    span_ticks: i64,
    start_half_ticks: i64,
    stop_half_ticks: i64,
    reference_ticks: i64,
    range_ticks: i64,
    unit: SpectrumAmplitudeUnit,
}
#[derive(Default)]
pub(super) struct State {
    input: Option<f64>,
    tracking_offset: Option<f64>,
    calibration: Option<f64>,
    pending: bool,
    pub(super) complete: bool,
    pub(super) ready: bool,
    time_capture: bool,
    requested_time: Option<bool>,
    sweep_span: Option<i64>,
    before: Option<Metadata>,
    captured: Option<Metadata>,
    amplitudes: Vec<f64>,
    legacy_capture: bool,
    marker_unit: Option<SpectrumAmplitudeUnit>,
}
#[derive(Clone, Copy)]
pub(super) enum Check {
    Domain(bool),
    Calibration,
    RangeGuard,
    Ready,
    IfReady,
    Scalar(Unit),
    MarkerY,
    Status,
    Serial,
    Point(f64),
    RefGuard(f64, SpectrumAmplitudeUnit),
    RefActual(f64, SpectrumAmplitudeUnit),
    Units(bool),
    MarkerGuard,
    MarkerMetadata(bool),
    SettingStatus(bool),
    SweepGuard(f64),
    SweepActual(f64),
    Setting(CatalogOperation, f64, f64),
    Before(bool),
    Metadata,
    Trace,
    Final,
}
fn bad() -> DriverError {
    error(
        ErrorKind::InvalidArgument,
        "Setting outside qualified 3585B contract",
    )
}
fn malformed() -> DriverError {
    error(ErrorKind::Parse, "Invalid native 3585B complete record")
}
fn device() -> DriverError {
    error(
        ErrorKind::Device,
        "3585B state/status violates normal capture contract",
    )
}
pub(super) fn operations() -> BTreeSet<Operation> {
    use CatalogOperation::*;
    [
        SpectrumAnalyzerSetStartFrequency,
        SpectrumAnalyzerSetSweepTime,
        SpectrumAnalyzerSetReferenceLevel,
        SpectrumAnalyzerFetchSpectrum,
        SpectrumAnalyzerSetStopFrequency,
        SpectrumAnalyzerSetFrequencyRange,
        SpectrumAnalyzerSetInputImpedance,
        SpectrumAnalyzerSetVerticalScale,
        SpectrumAnalyzerSetInputRange,
        SpectrumAnalyzerSetTrackingOffset,
        SpectrumAnalyzerSetTrackingOffsetEnabled,
        SpectrumAnalyzerFetchTrace,
        SpectrumAnalyzerSingleSweep,
        SpectrumAnalyzerWaitOpc,
        SpectrumAnalyzerWaitOpcWithTimeout,
        SpectrumAnalyzerReadSweepComplete,
        SpectrumAnalyzerCaptureTimeTrace,
        SpectrumAnalyzerFetchCompletedTimeTrace,
        SpectrumAnalyzerSweepContinuous,
        SpectrumAnalyzerClearTrace,
        SpectrumAnalyzerClearDisplay,
        SpectrumAnalyzerManualPoint,
        Reset,
        DeviceClear,
    ]
    .into_iter()
    .map(Operation::Catalog)
    .collect()
}
pub(super) fn requirements(op: CatalogOperation) -> instrument_scpi::MessageCapabilities {
    use CatalogOperation::*;
    let full = matches!(
        op,
        SpectrumAnalyzerCaptureTimeTrace
            | SpectrumAnalyzerFetchCompletedTimeTrace
            | SpectrumAnalyzerReadSweepComplete
            | SpectrumAnalyzerWaitOpcWithTimeout
            | SpectrumAnalyzerSetTrackingOffset
            | SpectrumAnalyzerSetTrackingOffsetEnabled
            | SpectrumAnalyzerSetStartFrequency
            | SpectrumAnalyzerSetSweepTime
            | SpectrumAnalyzerSetReferenceLevel
            | SpectrumAnalyzerFetchSpectrum
            | SpectrumAnalyzerSetStopFrequency
            | SpectrumAnalyzerSetFrequencyRange
            | SpectrumAnalyzerSetCenterFrequency
            | SpectrumAnalyzerSetSpan
            | SpectrumAnalyzerSetRbw
            | SpectrumAnalyzerSetVbw
            | SpectrumAnalyzerSetVerticalScale
            | SpectrumAnalyzerSetInputRange
            | SpectrumAnalyzerFetchTrace
            | SpectrumAnalyzerSingleSweep
            | SpectrumAnalyzerManualPoint
            | SpectrumAnalyzerSetRefLevel
            | SpectrumAnalyzerMarkerX
            | SpectrumAnalyzerMarkerY
            | SpectrumAnalyzerMarkerPeak
    );
    instrument_scpi::MessageCapabilities {
        max_body_bytes: if matches!(
            op,
            SpectrumAnalyzerFetchTrace
                | SpectrumAnalyzerFetchSpectrum
                | SpectrumAnalyzerCaptureTimeTrace
                | SpectrumAnalyzerFetchCompletedTimeTrace
        ) {
            12013
        } else if op == DeviceClear {
            0
        } else {
            256
        },
        raw_messages: full || op == SpectrumAnalyzerWaitOpc,
        end_of_message: full || op == SpectrumAnalyzerWaitOpc,
        bounded_queries: full || op == SpectrumAnalyzerWaitOpc,
        status_byte: true,
        exclusive_session: true,
        addressed_clear: op == DeviceClear,
    }
}
fn raw(command: &str, check: Check, max_bytes: usize) -> Step<Check> {
    Step::Raw {
        message: command.into(),
        check,
        max_bytes,
    }
}
pub(super) fn serial() -> Step<Check> {
    status()
}
fn status() -> Step<Check> {
    Step::ReadStatus {
        check: Check::Serial,
        timeout: Duration::from_secs(5),
    }
}
fn capture_status() -> Step<Check> {
    raw("D6,T4", Check::Status, 2)
}
fn poll(timeout: Duration) -> Step<Check> {
    Step::PollStatus {
        ready_mask: 8,
        error_mask: 1,
        timeout,
    }
}
fn hz(value: f64) -> Result<String> {
    if !value.is_finite()
        || !(0.0..=40_100_000.0).contains(&value)
        || value != (value * 10.0).round() / 10.0
    {
        return Err(bad());
    }
    Ok(format!("{value:.1}"))
}
fn normalize() -> Vec<Step<Check>> {
    [
        "DG", "AB0", "MH0", "TA1", "TB0", "TP0", "OF0", "NL0", "CN0", "CL", "AR0",
    ]
    .into_iter()
    .map(|s| Step::Write(s.into()))
    .collect()
}
fn start(legacy: bool) -> Vec<Step<Check>> {
    let mut s = vec![status()];
    if legacy {
        s.push(raw("D7,T4", Check::Units(true), 173));
    }
    s.extend(normalize());
    s.push(raw("D7,T4", Check::Before(legacy), 173));
    s.extend([
        Step::Write("S2".into()),
        Step::Write("CQ".into()),
        Step::Write("S2".into()),
    ]);
    s
}
fn decimal(text: &str) -> Result<f64> {
    // Display grouping uses spaces only between integer groups.
    let t = text.trim_matches(' ');
    let (sign, t) = if let Some(v) = t.strip_prefix('-') {
        ("-", v)
    } else if let Some(v) = t.strip_prefix('+') {
        ("+", v)
    } else {
        ("", t)
    };
    let mut parts = t.split('.');
    let int = parts.next().ok_or_else(malformed)?;
    let fraction = parts.next();
    if parts.next().is_some() {
        return Err(malformed());
    }
    let groups: Vec<_> = int.split(' ').collect();
    if groups.is_empty()
        || (groups[0].is_empty() && (groups.len() != 1 || fraction.is_none()))
        || !groups[0].bytes().all(|b| b.is_ascii_digit())
        || groups
            .iter()
            .skip(1)
            .any(|g| g.len() != 3 || !g.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(malformed());
    }
    if fraction.is_some_and(|v| v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit())) {
        return Err(malformed());
    }
    let value = format!(
        "{}{}{}",
        sign,
        groups.concat(),
        fraction.map(|v| format!(".{v}")).unwrap_or_default()
    )
    .parse::<f64>()
    .map_err(|_| malformed())?;
    if !value.is_finite() {
        return Err(malformed());
    }
    Ok(value)
}
fn labeled(text: &str, prefix: &str, suffix: &str) -> Result<f64> {
    decimal(
        text.trim()
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
            .ok_or_else(malformed)?,
    )
}
// Parse the displayed decimal exactly. Extra nonzero fractional digits must never round onto a grid.
fn decimal_ticks(text: &str, places: usize) -> Result<i64> {
    decimal(text)?; // Reuse strict sign/grouping/ASCII grammar, never its binary result.
    let t = text.trim_matches(' ');
    let (negative, t) = if let Some(t) = t.strip_prefix('-') {
        (true, t)
    } else {
        (false, t.strip_prefix('+').unwrap_or(t))
    };
    let (whole, fraction) = t.split_once('.').unwrap_or((t, ""));
    if fraction.len() > places && fraction[places..].bytes().any(|b| b != b'0') {
        return Err(malformed());
    }
    let whole = whole.replace(' ', "");
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<i64>().map_err(|_| malformed())?
    };
    let mut fractional = fraction.chars().take(places).collect::<String>();
    while fractional.len() < places {
        fractional.push('0');
    }
    let fractional = fractional.parse::<i64>().map_err(|_| malformed())?;
    let ticks = whole
        .checked_mul(10_i64.pow(places as u32))
        .and_then(|n| n.checked_add(fractional))
        .ok_or_else(malformed)?;
    Ok(if negative { -ticks } else { ticks })
}
fn frequency_ticks(text: &str, prefix: &str) -> Result<i64> {
    let t = text.trim().strip_prefix(prefix).ok_or_else(malformed)?;
    if let Some(n) = t.strip_suffix(" KHz") {
        decimal_ticks(n, 4)
    } else if let Some(n) = t.strip_suffix(" Hz") {
        decimal_ticks(n, 1)
    } else {
        Err(malformed())
    }
}
fn frequency(text: &str, prefix: &str) -> Result<f64> {
    Ok(frequency_ticks(text, prefix)? as f64 / 10.0)
}
fn level_ticks(text: &str, prefix: &str) -> Result<(i64, SpectrumAmplitudeUnit)> {
    for (suffix, unit) in [
        (" dBm", SpectrumAmplitudeUnit::Dbm),
        (" dBV", SpectrumAmplitudeUnit::Dbv),
        (" dBv", SpectrumAmplitudeUnit::Dbv),
    ] {
        if let Some(n) = text
            .trim()
            .strip_prefix(prefix)
            .and_then(|s| s.strip_suffix(suffix))
        {
            return Ok((decimal_ticks(n, 1)?, unit));
        }
    }
    Err(malformed())
}
fn log_level(text: &str, prefix: &str) -> Result<(f64, SpectrumAmplitudeUnit)> {
    for (suffix, unit) in [
        (" dBm", SpectrumAmplitudeUnit::Dbm),
        (" dBV", SpectrumAmplitudeUnit::Dbv),
        (" dBv", SpectrumAmplitudeUnit::Dbv),
    ] {
        if text.trim().ends_with(suffix) {
            return Ok((labeled(text, prefix, suffix)?, unit));
        }
    }
    Err(malformed())
}
// Table 3-9-9a permits three significant digits in remote reference entry.
fn reference_text(value: f64) -> Result<String> {
    if !value.is_finite()
        || !(-160.0..=60.0).contains(&value)
        || value != (value * 10.0).round() / 10.0
    {
        return Err(bad());
    }
    let text = if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.1}")
    };
    if text.chars().filter(char::is_ascii_digit).count() > 3 {
        return Err(bad());
    }
    Ok(text)
}
#[allow(clippy::manual_is_multiple_of)]
fn sweep_text(seconds: f64) -> Result<String> {
    if !seconds.is_finite() || !(0.2..=999_999.0).contains(&seconds) {
        return Err(bad());
    }
    let ticks = (seconds * 10.0).round() as u64;
    if seconds != ticks as f64 / 10.0
        || if seconds < 100_000.0 {
            ticks % 2 != 0
        } else {
            ticks % 10 != 0
        }
    {
        return Err(bad());
    }
    Ok(if ticks % 10 == 0 {
        (ticks / 10).to_string()
    } else {
        format!("{}.{:01}", ticks / 10, ticks % 10)
    })
}
fn setting_status(bytes: &[u8], allow_uncal: bool) -> Result<()> {
    if bytes.len() != 2 {
        return Err(malformed());
    }
    // Sweeping/down-range are normal during configuration; overload/trip/LO/cal errors are not.
    let mask = if allow_uncal { 0x55 } else { 0x5d };
    if bytes[0] & mask != 0
        || !matches!(bytes[1], 0 | 8 | 13 | 22 | 29 | 30 | 32 | 33)
        || bytes[0] & 32 != 0 && bytes[1] == 0
    {
        return Err(device());
    }
    Ok(())
}
fn display_resolution(seconds: f64) -> f64 {
    if seconds < 100.0 {
        0.2
    } else if seconds < 1000.0 {
        1.0
    } else if seconds < 6000.0 {
        6.0
    } else if seconds < 360_000.0 {
        360.0
    } else {
        3600.0
    }
}
#[allow(clippy::manual_is_multiple_of)]
fn metadata(bytes: &[u8]) -> Result<Metadata> {
    if bytes.len() != 173 || !bytes.is_ascii() {
        return Err(malformed());
    }
    let body = std::str::from_utf8(bytes).map_err(|_| malformed())?;
    let widths = [14, 25, 9, 15, 14, 22, 20, 11, 11, 12];
    let mut pos = 0;
    let mut lines = Vec::new();
    for width in widths {
        if &bytes[pos + width..pos + width + 2] != b"\r\n" {
            return Err(malformed());
        }
        lines.push(&body[pos..pos + width]);
        pos += width + 2;
    }
    if body
        .bytes()
        .any(|b| b.is_ascii_control() && !matches!(b, b'\r' | b'\n'))
    {
        return Err(malformed());
    }
    if lines
        .iter()
        .any(|line| line.bytes().any(|b| b.is_ascii_control()))
    {
        return Err(malformed());
    }
    let (start, stop, span_ticks, start_half_ticks, stop_half_ticks) =
        if lines[5].starts_with("START ") {
            let a = frequency_ticks(lines[5], "START ")?;
            let b = frequency_ticks(lines[6], "STOP ")?;
            if !(0..=401_000_000).contains(&a) || !(0..=401_000_000).contains(&b) {
                return Err(device());
            }
            (a as f64 / 10.0, b as f64 / 10.0, b - a, 2 * a, 2 * b)
        } else {
            let center = frequency_ticks(lines[5], "CENTER ")?;
            let span = frequency_ticks(lines[6], "SPAN ")?;
            if !(0..=401_000_000).contains(&center) || !(0..=401_000_000).contains(&span) {
                return Err(device());
            }
            // Odd tenth-Hz spans have half-tenth endpoints. Preserve the displayed SPAN exactly.
            (
                (2 * center - span) as f64 / 20.0,
                (2 * center + span) as f64 / 20.0,
                span,
                2 * center - span,
                2 * center + span,
            )
        };
    if !(0.0..=40_100_000.0).contains(&start) || stop < start || stop > 40_100_000.0 {
        return Err(device());
    }
    let (reference_ticks, unit) = level_ticks(lines[0], "REF ")?;
    let (range_ticks, range_unit) = level_ticks(lines[3], "RANGE ")?;
    if unit != range_unit {
        return Err(malformed());
    }
    let sweep = lines[9].trim().strip_prefix("ST ").ok_or_else(malformed)?;
    let (number, time_unit) = sweep.rsplit_once(' ').ok_or_else(malformed)?;
    let native_ticks = decimal_ticks(number, 1)?;
    let multiplier = match time_unit {
        "SEC" => 1,
        "MIN" => 60,
        "HR" | "HRS" => 3600,
        _ => return Err(malformed()),
    };
    let sweep_ticks = native_ticks.checked_mul(multiplier).ok_or_else(malformed)?;
    let (grid_ok, sweep_resolution_ticks) = match time_unit {
        "SEC" => (
            (2..=10000).contains(&sweep_ticks)
                && if sweep_ticks < 1000 {
                    sweep_ticks % 2 == 0
                } else {
                    sweep_ticks % 10 == 0
                },
            if sweep_ticks < 1000 { 2 } else { 10 },
        ),
        "MIN" => ((9960..=60000).contains(&sweep_ticks), 60),
        "HR" | "HRS" => (
            (57600..=2_147_481_600).contains(&sweep_ticks)
                && (sweep_ticks < 3_600_000 || native_ticks % 10 == 0),
            if sweep_ticks < 3_600_000 { 3600 } else { 36000 },
        ),
        _ => (false, 0),
    };
    if !grid_ok {
        return Err(malformed());
    }
    let seconds = sweep_ticks as f64 / 10.0;
    let m = Metadata {
        start,
        stop,
        span_ticks,
        start_half_ticks,
        stop_half_ticks,
        unit,
        reference_ticks,
        range_ticks,
        reference: reference_ticks as f64 / 10.0,
        range: range_ticks as f64 / 10.0,
        division: labeled(lines[2], "", " dB/DIV")?,
        rbw: frequency(lines[7], "RBW ")?,
        vbw: frequency(lines[8], "VBW ")?,
        sweep_seconds: seconds,
        sweep_ticks,
        sweep_resolution_ticks,
    };
    if !(0.0..=40_100_000.0).contains(&m.start)
        || m.stop < m.start
        || m.stop > 40_100_000.0
        || ![1.0, 2.0, 5.0, 10.0].contains(&m.division)
        || ![
            3.0, 10.0, 30.0, 100.0, 300.0, 1000.0, 3000.0, 10000.0, 30000.0,
        ]
        .contains(&m.rbw)
        || ![
            1.0, 3.0, 10.0, 30.0, 100.0, 300.0, 1000.0, 3000.0, 10000.0, 30000.0,
        ]
        .contains(&m.vbw)
        || seconds <= 0.0
        || !(-40.0..=40.0).contains(&m.range)
        || m.reference_ticks < m.range_ticks - 1000
        || m.reference_ticks > m.range_ticks + 100
    {
        return Err(device());
    }
    Ok(m)
}
fn status_check(bytes: &[u8]) -> Result<()> {
    if bytes.len() != 2 {
        return Err(malformed());
    }
    let b = bytes[0];
    if b & 0xdd != 0
        || if b & 0x20 != 0 {
            !matches!(bytes[1], 8 | 13 | 22 | 29 | 30 | 32 | 33)
        } else {
            !matches!(bytes[1], 0 | 8 | 13 | 22 | 29 | 30 | 32 | 33)
        }
    {
        return Err(device());
    }
    Ok(())
}
impl Core {
    pub(super) fn trace_budget(&self, r: &CatalogRequest) -> Result<Duration> {
        let seconds = match r {
            CatalogRequest::SpectrumAnalyzerWaitOpcWithTimeout { seconds } => Some(*seconds),
            CatalogRequest::SpectrumAnalyzerReadSweepComplete { timeout_seconds }
            | CatalogRequest::SpectrumAnalyzerCaptureTimeTrace { timeout_seconds } => {
                *timeout_seconds
            }
            _ => None,
        };
        let d = if let Some(s) = seconds {
            if !s.is_finite() || s <= 0.0 || s > 600.0 || s != (s * 1000.0).round() / 1000.0 {
                return Err(bad());
            }
            Duration::from_millis((s * 1000.0).round() as u64)
        } else {
            self.sweep_timeout
        };
        Ok(d)
    }
    pub(super) fn retire_on_mutation(&mut self, r: &CatalogRequest) {
        if !matches!(
            r,
            CatalogRequest::SpectrumAnalyzerWaitOpc
                | CatalogRequest::SpectrumAnalyzerWaitOpcWithTimeout { .. }
                | CatalogRequest::SpectrumAnalyzerReadSweepComplete { .. }
                | CatalogRequest::SpectrumAnalyzerFetchCompletedTimeTrace
        ) {
            let mut s = self.state.lock().unwrap();
            s.complete = false;
        }
    }
    fn reference_plan(&self, value: f64, unit: SpectrumAmplitudeUnit) -> Result<Vec<Step<Check>>> {
        let text = reference_text(value)?;
        let suffix = if unit == SpectrumAmplitudeUnit::Dbm {
            "DM"
        } else {
            "DV"
        };
        Ok(vec![
            status(),
            raw("D6,T4", Check::SettingStatus(true), 2),
            raw("D7,T4", Check::RefGuard(value, unit), 173),
            Step::Write(format!("RL{text}{suffix}")),
            status(),
            raw("D6,T4", Check::SettingStatus(true), 2),
            raw("D7,T4", Check::RefActual(value, unit), 173),
        ])
    }
    pub(super) fn trace_commit(&mut self, r: &CatalogRequest) {
        use CatalogRequest::*;
        let mut state = self.state.lock().unwrap();
        match r {
            SpectrumAnalyzerSetInputImpedance { ohms } => {
                state.input = Some(*ohms);
                if *ohms != 1_000_000.0 {
                    state.calibration = Some(*ohms);
                }
            }
            Reset => {
                state.input = Some(50.0);
                state.calibration = Some(50.0);
                state.pending = false;
                state.complete = false;
                state.tracking_offset = None;
            }
            DeviceClear => {
                *state = State::default();
            }
            SpectrumAnalyzerSetTrackingOffset { hz } => {
                state.tracking_offset = Some(*hz);
                state.pending = false;
            }
            SpectrumAnalyzerSingleSweep => {
                state.pending = true;
                state.complete = false;
            }
            SpectrumAnalyzerWaitOpc | SpectrumAnalyzerWaitOpcWithTimeout { .. } => {
                state.pending = false;
                state.complete = true;
            }
            SpectrumAnalyzerReadSweepComplete { .. } => {
                if state.ready {
                    state.pending = false;
                    state.complete = true;
                }
            }
            SpectrumAnalyzerCaptureTimeTrace { .. } | SpectrumAnalyzerFetchCompletedTimeTrace => {
                state.pending = false;
                state.complete = false;
                state.before = None;
            }
            SpectrumAnalyzerSetTrackingOffsetEnabled { enabled: false } => {
                state.tracking_offset = None;
                state.pending = false;
                state.complete = false;
            }
            _ => {
                state.pending = false;
            }
        }
    }
    pub(super) fn trace_prepare(&self, r: &CatalogRequest) -> Option<Result<Vec<Step<Check>>>> {
        if !self.extended {
            return None;
        }
        use CatalogRequest::*;
        if self.state.lock().unwrap().pending
            && !matches!(
                r,
                SpectrumAnalyzerWaitOpc
                    | SpectrumAnalyzerWaitOpcWithTimeout { .. }
                    | SpectrumAnalyzerReadSweepComplete { .. }
                    | DeviceClear
                    | Reset
            )
        {
            return Some(Err(bad()));
        }
        let result = (|| {
            let mut commands = Vec::<String>::new();
            match r {
                SpectrumAnalyzerSetRefLevel { dbm } => {
                    if !(-140.0..=50.0).contains(dbm) {
                        return Err(bad());
                    }
                    return self.reference_plan(*dbm, SpectrumAmplitudeUnit::Dbm);
                }
                SpectrumAnalyzerSetReferenceLevel {
                    level,
                    amplitude_unit,
                } => return self.reference_plan(*level, *amplitude_unit),
                SpectrumAnalyzerSetSweepTime { seconds } => {
                    let value = sweep_text(*seconds)?;
                    return Ok(vec![
                        status(),
                        raw("D6,T4", Check::SettingStatus(true), 2),
                        raw("D7,T4", Check::SweepGuard(*seconds), 173),
                        Step::Write(format!("ST{value}SC")),
                        status(),
                        raw("D6,T4", Check::SettingStatus(false), 2),
                        raw("D7,T4", Check::SweepActual(*seconds), 173),
                    ]);
                }
                SpectrumAnalyzerMarkerX | SpectrumAnalyzerMarkerY | SpectrumAnalyzerMarkerPeak => {
                    let mut steps = vec![status()];
                    if matches!(r, SpectrumAnalyzerMarkerY) {
                        steps.push(raw("D7,T4", Check::MarkerGuard, 173));
                    }
                    steps.extend([
                        Step::Write("DG".into()),
                        Step::Write("OF0".into()),
                        Step::Write("NL0".into()),
                        Step::Write("CN0".into()),
                        Step::Write("CL".into()),
                        raw(
                            "D7,T4",
                            Check::MarkerMetadata(matches!(r, SpectrumAnalyzerMarkerY)),
                            173,
                        ),
                    ]);
                    if matches!(r, SpectrumAnalyzerMarkerPeak) {
                        steps.push(Step::Write("SP".into()));
                    } else {
                        steps.push(Step::Query(
                            "D2,T6".into(),
                            if matches!(r, SpectrumAnalyzerMarkerX) {
                                Check::Scalar(Unit::Hertz)
                            } else {
                                Check::MarkerY
                            },
                        ));
                    }
                    steps.push(status());
                    return Ok(steps);
                }
                SpectrumAnalyzerSetCenterFrequency { hz: v } => {
                    commands.push(format!("CF{}HZ", integer_hz(*v)?))
                }
                SpectrumAnalyzerSetSpan { hz: v } => {
                    if *v != 0.0 {
                        integer_hz(*v)?;
                    }
                    commands.push(format!("FS{}HZ", hz(*v)?));
                }
                SpectrumAnalyzerSetRbw { hz: v } | SpectrumAnalyzerSetVbw { hz: v } => {
                    let n = integer_hz(*v)?;
                    let video = matches!(r, SpectrumAnalyzerSetVbw { .. });
                    if ![3, 10, 30, 100, 300, 1000, 3000, 10000, 30000].contains(&n)
                        && !(video && n == 1)
                    {
                        return Err(bad());
                    }
                    commands.push(format!("{}{}HZ", if video { "VB" } else { "RB" }, n));
                }
                SpectrumAnalyzerSetStartFrequency { hz: v } => {
                    commands.push(format!("FA{}HZ", hz(*v)?))
                }
                SpectrumAnalyzerSetStopFrequency { hz: v } => {
                    commands.push(format!("FB{}HZ", hz(*v)?))
                }
                SpectrumAnalyzerSetFrequencyRange { start_hz, stop_hz } => {
                    let a = hz(*start_hz)?;
                    let b = hz(*stop_hz)?;
                    if stop_hz < start_hz {
                        return Err(bad());
                    }
                    commands.extend([format!("FA{a}HZ"), format!("FB{b}HZ")]);
                }
                SpectrumAnalyzerSetInputImpedance { ohms } => commands.push(
                    match *ohms {
                        50.0 => "I2",
                        75.0 => "I3",
                        1_000_000.0 => "I1",
                        _ => return Err(bad()),
                    }
                    .into(),
                ),
                SpectrumAnalyzerSetVerticalScale { db_per_division: v } => {
                    if ![1.0, 2.0, 5.0, 10.0].contains(v) {
                        return Err(bad());
                    }
                    commands.push(format!("DD{}DB", *v as u32));
                }
                SpectrumAnalyzerSetInputRange { range } => {
                    if !(1..=12).contains(range) {
                        return Err(bad());
                    }
                    commands.push(format!("R{range:02}"));
                }
                SpectrumAnalyzerSetTrackingOffset { hz: v } => {
                    if !(0.0..=1500.0).contains(v) || *v != (*v * 10.0).round() / 10.0 {
                        return Err(bad());
                    }
                    commands.extend(["TO1".into(), format!("CS{v:.1}HZ"), "AC1".into()]);
                }
                SpectrumAnalyzerSetTrackingOffsetEnabled { enabled: false } => {
                    commands.extend(["TO0".into(), "AC1".into()])
                }
                SpectrumAnalyzerSetTrackingOffsetEnabled { enabled: true } => {
                    let offset = self.state.lock().unwrap().tracking_offset.ok_or_else(bad)?;
                    commands.extend(["TO1".into(), format!("CS{offset:.1}HZ"), "AC1".into()])
                }
                SpectrumAnalyzerClearTrace => commands.push("CA".into()),
                SpectrumAnalyzerClearDisplay => commands.push("CL".into()),
                SpectrumAnalyzerSweepContinuous { enabled } => {
                    commands.push(if *enabled { "S1" } else { "S2" }.into())
                }
                Reset => return Ok(vec![Step::Write("PO0".into()), status()]),
                DeviceClear => return Ok(vec![Step::DeviceClear, status()]),
                SpectrumAnalyzerSingleSweep => {
                    self.state.lock().unwrap().requested_time = None;
                    return Ok(start(false));
                }
                SpectrumAnalyzerReadSweepComplete { .. } => {
                    let state = self.state.lock().unwrap();
                    if state.complete {
                        return Ok(vec![]);
                    }
                    if !state.pending {
                        return Err(bad());
                    }
                    drop(state);
                    return Ok(vec![
                        Step::ReadStatus {
                            check: Check::Ready,
                            timeout: self.trace_budget(r)?,
                        },
                        Step::When {
                            condition: Check::IfReady,
                            step: Box::new(Step::Write("CC".into())),
                        },
                        Step::When {
                            condition: Check::IfReady,
                            step: Box::new(capture_status()),
                        },
                    ]);
                }
                SpectrumAnalyzerWaitOpc | SpectrumAnalyzerWaitOpcWithTimeout { .. } => {
                    if self.state.lock().unwrap().complete {
                        return Ok(vec![]);
                    }
                    if !self.state.lock().unwrap().pending {
                        return Err(bad());
                    }
                    return Ok(vec![
                        poll(self.trace_budget(r)?),
                        Step::Write("CC".into()),
                        capture_status(),
                    ]);
                }
                SpectrumAnalyzerFetchTrace
                | SpectrumAnalyzerFetchSpectrum
                | SpectrumAnalyzerCaptureTimeTrace { .. }
                | SpectrumAnalyzerFetchCompletedTimeTrace => {
                    let time = matches!(
                        r,
                        SpectrumAnalyzerCaptureTimeTrace { .. }
                            | SpectrumAnalyzerFetchCompletedTimeTrace
                    );
                    let completed = matches!(r, SpectrumAnalyzerFetchCompletedTimeTrace);
                    if time && !self.ungated {
                        return Err(bad());
                    }
                    let state = self.state.lock().unwrap();
                    if state.input.is_none()
                        || completed
                            && (!state.complete
                                || !state.time_capture
                                || !state.before.as_ref().is_some_and(|m| m.start == m.stop))
                    {
                        return Err(bad());
                    }
                    drop(state);
                    let mut s = if completed {
                        vec![capture_status()]
                    } else {
                        let mut s = vec![raw("D7,T4", Check::Domain(time), 173)];
                        s.extend(start(matches!(r, SpectrumAnalyzerFetchTrace)));
                        s.extend([poll(self.trace_budget(r)?), Step::Write("CC".into())]);
                        s
                    };
                    s.extend([
                        capture_status(),
                        raw("D7,T4", Check::Metadata, 173),
                        raw("D3,T4", Check::Trace, 12013),
                        raw("D7,T4", Check::Final, 173),
                        capture_status(),
                    ]);
                    return Ok(s);
                }
                SpectrumAnalyzerManualPoint { hz: v } => {
                    let value = hz(*v)?;
                    return Ok(vec![
                        status(),
                        raw("D7,T4", Check::Point(*v), 173),
                        Step::Write("CQ".into()),
                        Step::Write(format!("S3{value}HZ")),
                        poll(self.trace_budget(r)?),
                        Step::Write("CC".into()),
                        capture_status(),
                    ]);
                }
                _ => {
                    return Err(error(
                        ErrorKind::UnsupportedOperation,
                        "Use scalar native plan",
                    ))
                }
            };
            let mut s = vec![status()];
            if matches!(r, SpectrumAnalyzerSetInputRange { .. }) {
                s.push(raw("D7,T4", Check::RangeGuard, 173));
            }
            s.extend(commands.into_iter().map(Step::Write));
            if matches!(
                r,
                SpectrumAnalyzerSetTrackingOffset { .. }
                    | SpectrumAnalyzerSetTrackingOffsetEnabled { .. }
            ) {
                s.push(raw("D6,T4", Check::Calibration, 2));
            }
            s.push(status());
            let values = match r {
                SpectrumAnalyzerSetStartFrequency { hz }
                | SpectrumAnalyzerSetStopFrequency { hz }
                | SpectrumAnalyzerSetCenterFrequency { hz }
                | SpectrumAnalyzerSetSpan { hz }
                | SpectrumAnalyzerSetRbw { hz }
                | SpectrumAnalyzerSetVbw { hz } => Some((*hz, 0.0)),
                SpectrumAnalyzerSetFrequencyRange { start_hz, stop_hz } => {
                    Some((*start_hz, *stop_hz))
                }
                SpectrumAnalyzerSetVerticalScale { db_per_division } => {
                    Some((*db_per_division, 0.0))
                }
                SpectrumAnalyzerSetInputRange { range } => Some((f64::from(*range), 0.0)),
                _ => None,
            };
            if let Some((a, b)) = values {
                s.push(raw("D7,T4", Check::Setting(r.operation(), a, b), 173));
            }
            Ok(s)
        })();
        if matches!(result,Err(ref e) if e.kind==ErrorKind::UnsupportedOperation) {
            None
        } else {
            Some(result)
        }
    }
    pub(super) fn trace_decode(&self, c: Check, b: &[u8]) -> Result<Option<CatalogReply>> {
        let mut s = self.state.lock().unwrap();
        match c {
            Check::IfReady => return Err(malformed()),
            Check::Ready => {
                if b.len() != 1 {
                    return Err(malformed());
                }
                if b[0] & 1 != 0 {
                    return Err(device());
                }
                s.ready = b[0] & 8 != 0;
                return Ok(Some(CatalogReply::Boolean(s.ready)));
            }
            Check::Calibration => setting_status(b, false)?,
            Check::RangeGuard => {
                let m = metadata(b)?;
                if s.input.is_none()
                    || m.unit == SpectrumAmplitudeUnit::Dbm && s.calibration.is_none()
                {
                    return Err(bad());
                }
            }
            Check::Domain(time) => {
                let m = metadata(b)?;
                if (m.stop == m.start) != time || m.stop < m.start {
                    return Err(bad());
                }
                if m.unit == SpectrumAmplitudeUnit::Dbm && s.calibration.is_none() {
                    return Err(bad());
                }
                s.time_capture = time;
                s.requested_time = Some(time);
            }
            Check::RefGuard(target, unit) => {
                let m = metadata(b)?;
                let target_ticks = (target * 10.0).round() as i64;
                if m.unit == unit
                    && (target_ticks < m.range_ticks - 1000 || target_ticks > m.range_ticks + 100)
                {
                    return Err(bad());
                }
            }
            Check::RefActual(target, unit) => {
                let m = metadata(b)?;
                if m.reference != target || m.unit != unit {
                    return Err(device());
                }
            }
            Check::Setting(op, a, z) => {
                let m = metadata(b)?;
                let valid = match op {
                    CatalogOperation::SpectrumAnalyzerSetStartFrequency => {
                        m.start_half_ticks == (a * 20.0).round() as i64
                    }
                    CatalogOperation::SpectrumAnalyzerSetStopFrequency => {
                        m.stop_half_ticks == (a * 20.0).round() as i64
                    }
                    CatalogOperation::SpectrumAnalyzerSetFrequencyRange => {
                        m.start_half_ticks == (a * 20.0).round() as i64
                            && m.stop_half_ticks == (z * 20.0).round() as i64
                    }
                    CatalogOperation::SpectrumAnalyzerSetCenterFrequency => {
                        m.start_half_ticks + m.stop_half_ticks == (a * 40.0).round() as i64
                    }
                    CatalogOperation::SpectrumAnalyzerSetSpan => {
                        m.span_ticks == (a * 10.0).round() as i64
                    }
                    CatalogOperation::SpectrumAnalyzerSetRbw => m.rbw == a,
                    CatalogOperation::SpectrumAnalyzerSetVbw => m.vbw == a,
                    CatalogOperation::SpectrumAnalyzerSetVerticalScale => m.division == a,
                    CatalogOperation::SpectrumAnalyzerSetInputRange => {
                        let nominal = (-30 + 5 * a as i64) * 10;
                        if m.unit == SpectrumAmplitudeUnit::Dbm {
                            m.range_ticks
                                == nominal
                                    - if s.input == Some(1_000_000.0) && s.calibration == Some(75.0)
                                    {
                                        18
                                    } else {
                                        0
                                    }
                        } else if s.input == Some(75.0) {
                            let lower = (nominal * 10 - 1125).div_euclid(10);
                            m.range_ticks == lower || m.range_ticks == lower + 1
                        } else {
                            m.range_ticks == nominal - 130
                        }
                    }
                    _ => false,
                };
                if !valid {
                    return Err(device());
                }
            }
            Check::Units(legacy_amplitude) => {
                let m = metadata(b)?;
                if legacy_amplitude
                    && (m.unit != SpectrumAmplitudeUnit::Dbm
                        || s.input == Some(1_000_000.0) && s.calibration.is_none())
                {
                    return Err(bad());
                }
            }
            Check::MarkerGuard => {
                let m = metadata(b)?;
                if m.unit == SpectrumAmplitudeUnit::Dbm
                    && s.input == Some(1_000_000.0)
                    && s.calibration.is_none()
                {
                    return Err(bad());
                }
                s.marker_unit = Some(m.unit);
            }
            Check::MarkerMetadata(check_amplitude) => {
                let m = metadata(b)?;
                if check_amplitude {
                    let field = std::str::from_utf8(&b[71..85]).map_err(|_| malformed())?;
                    if Some(m.unit) != s.marker_unit
                        || log_level(field, "").map(|(_, unit)| unit) != Ok(m.unit)
                    {
                        return Err(bad());
                    }
                }
            }
            Check::SettingStatus(allow_uncal) => setting_status(b, allow_uncal)?,
            Check::SweepGuard(target) => {
                let m = metadata(b)?;
                s.sweep_span = Some(m.span_ticks);
                let factor = if m.rbw >= 10_000.0 { 10 } else { 200 };
                if m.span_ticks < 0
                    || m.span_ticks > 0 && (target * 10.0).round() as i64 > m.span_ticks * factor
                {
                    return Err(bad());
                }
            }
            Check::SweepActual(target) => {
                let m = metadata(b)?;
                if s.sweep_span != Some(m.span_ticks) {
                    return Err(device());
                }
                let target_ticks = (target * 10.0).round() as i64;
                let expected_resolution = (display_resolution(target) * 10.0) as i64;
                let resolution = expected_resolution.max(m.sweep_resolution_ticks);
                if if target_ticks < 1000 || m.sweep_ticks < 1000 {
                    m.sweep_ticks != target_ticks
                } else {
                    (m.sweep_ticks - target_ticks).abs() >= resolution
                } {
                    return Err(device());
                }
            }
            Check::Serial => {
                if b.len() != 1 {
                    return Err(malformed());
                }
                if b[0] & 1 != 0 {
                    return Err(device());
                }
            }
            Check::Point(hz) => {
                let m = metadata(b)?;
                if hz < m.start || hz > m.stop {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "manual point outside current span",
                    ));
                }
            }
            Check::Status => status_check(b)?,
            Check::Before(legacy) => {
                let m = metadata(b)?;
                if s.requested_time
                    .is_some_and(|time| (m.start == m.stop) != time)
                    || s.requested_time.is_some()
                        && m.unit == SpectrumAmplitudeUnit::Dbm
                        && s.calibration.is_none()
                {
                    return Err(bad());
                }
                if legacy && m.unit != SpectrumAmplitudeUnit::Dbm {
                    return Err(bad());
                }
                s.legacy_capture = legacy;
                // SingleSweep may later serve a completed zero-span fetch.
                s.time_capture = m.stop == m.start;
                s.before = Some(m);
                s.captured = None;
                s.amplitudes.clear();
            }
            Check::Metadata => {
                let m = metadata(b)?;
                if Some(&m) != s.before.as_ref()
                    || m.stop < m.start
                    || ((m.stop == m.start) != s.time_capture)
                    || m.unit == SpectrumAmplitudeUnit::Dbm && s.calibration.is_none()
                {
                    return Err(device());
                }
                s.captured = Some(m);
            }
            Check::Trace => {
                if b.len() != 12013 || !b.ends_with(b"\r\n") || !b.is_ascii() {
                    return Err(malformed());
                }
                let text = std::str::from_utf8(&b[..12011]).map_err(|_| malformed())?;
                let fields: Vec<_> = text.split(',').collect();
                if fields.len() != 1001 {
                    return Err(malformed());
                }
                let mut values = Vec::with_capacity(1001);
                for f in fields {
                    if f.len() != 11 || !f.ends_with("E-0") {
                        return Err(malformed());
                    }
                    let fixed = &f[..8];
                    let v = if fixed[1..5].bytes().all(|b| b == b' ') {
                        field(&format!("{}   0{}", &fixed[..1], &fixed[5..]), 4, 2)?
                    } else {
                        field(fixed, 4, 2)?
                    };
                    values.push(v);
                }
                s.amplitudes = values;
            }
            Check::Final => {
                let m = metadata(b)?;
                if Some(&m) != s.captured.as_ref() || s.amplitudes.len() != 1001 {
                    return Err(device());
                }
                if s.time_capture {
                    let step = m.sweep_seconds / 1000.0;
                    let mut times: Vec<_> = (0..1001).map(|i| f64::from(i) * step).collect();
                    times[1000] = m.sweep_seconds;
                    return Ok(Some(CatalogReply::SpectrumTimeTrace(SpectrumTimeTrace {
                        nominal_time_s: times,
                        amplitudes: s.amplitudes.clone(),
                        amplitude_unit: m.unit,
                        reported_sweep_time_seconds: m.sweep_seconds,
                        carrier_hz: m.start,
                        time_basis: SpectrumTimeBasis::NominalSweepPositions,
                        resolution_bandwidth_hz: m.rbw,
                        video_bandwidth_hz: Some(m.vbw),
                        video_filter_enabled: Some(true),
                        reference_level: m.reference,
                        db_per_division: m.division,
                        representation: SpectrumRepresentation::PeakBins,
                        bin_duration_s: step,
                        input_impedance_ohms: s.input,
                        dbm_calibration_impedance_ohms: if m.unit == SpectrumAmplitudeUnit::Dbm {
                            s.calibration
                        } else {
                            None
                        },
                    })));
                }
                let step = (m.stop - m.start) / 1000.0;
                let mut f: Vec<_> = (0..1001).map(|i| m.start + f64::from(i) * step).collect();
                f[1000] = m.stop;
                if !s.legacy_capture {
                    return Ok(Some(CatalogReply::SpectrumCapture(SpectrumCapture {
                        frequency_hz: f,
                        amplitudes: s.amplitudes.clone(),
                        start_hz: m.start,
                        stop_hz: m.stop,
                        resolution_bandwidth_hz: m.rbw,
                        video_bandwidth_hz: Some(m.vbw),
                        video_filter_enabled: Some(true),
                        reference_level: m.reference,
                        db_per_division: m.division,
                        representation: SpectrumRepresentation::PeakBins,
                        bin_width_hz: Some(step),
                        input_impedance_ohms: s.input,
                        dbm_calibration_impedance_ohms: if m.unit == SpectrumAmplitudeUnit::Dbm {
                            s.calibration
                        } else {
                            None
                        },
                        amplitude_unit: m.unit,
                        reported_sweep_time_seconds: Some(m.sweep_seconds),
                    })));
                }
                return Ok(Some(CatalogReply::SpectrumTrace(SpectrumTrace {
                    frequency_hz: f,
                    amplitude_dbm: s.amplitudes.clone(),
                    start_hz: m.start,
                    stop_hz: m.stop,
                    resolution_bandwidth_hz: m.rbw,
                    video_bandwidth_hz: Some(m.vbw),
                    video_filter_enabled: Some(true),
                    reference_level_dbm: m.reference,
                    db_per_division: m.division,
                    representation: SpectrumRepresentation::PeakBins,
                    bin_width_hz: Some(step),
                    input_impedance_ohms: s.input,
                    dbm_calibration_impedance_ohms: s.calibration,
                })));
            }
            Check::Scalar(_) | Check::MarkerY => return Err(malformed()),
        }
        Ok(None)
    }

    pub(super) fn marker_unit(&self) -> Result<Unit> {
        match self.state.lock().unwrap().marker_unit {
            Some(SpectrumAmplitudeUnit::Dbm) => Ok(Unit::Dbm),
            Some(SpectrumAmplitudeUnit::Dbv) => Ok(Unit::Dbv),
            None => Err(error(
                ErrorKind::DriverContractViolation,
                "3585B marker amplitude requires verified units",
            )),
        }
    }
}
