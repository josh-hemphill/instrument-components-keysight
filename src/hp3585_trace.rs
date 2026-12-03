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
}
#[derive(Default)]
pub(super) struct State {
    input: Option<f64>,
    tracking_offset: Option<f64>,
    calibration: Option<f64>,
    pending: bool,
    before: Option<Metadata>,
    captured: Option<Metadata>,
    amplitudes: Vec<f64>,
}
#[derive(Clone, Copy)]
pub(super) enum Check {
    Scalar(Unit),
    Status,
    Serial,
    Point(f64),
    RefGuard(f64),
    RefActual(f64),
    Units,
    Setting(CatalogOperation, f64, f64),
    Before,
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
        SpectrumAnalyzerSetStartFrequency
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
        max_body_bytes: if op == SpectrumAnalyzerFetchTrace {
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
fn start() -> Vec<Step<Check>> {
    let mut s = vec![status()];
    s.extend(normalize());
    s.push(raw("D7,T4", Check::Before, 173));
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
fn frequency(text: &str, prefix: &str) -> Result<f64> {
    let t = text.trim().strip_prefix(prefix).ok_or_else(malformed)?;
    if let Some(v) = t.strip_suffix(" KHz") {
        Ok(decimal(v)? * 1000.0)
    } else if let Some(v) = t.strip_suffix(" Hz") {
        decimal(v)
    } else {
        Err(malformed())
    }
}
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
    let (start, stop) = if lines[5].starts_with("START ") {
        (
            frequency(lines[5], "START ")?,
            frequency(lines[6], "STOP ")?,
        )
    } else {
        let center = frequency(lines[5], "CENTER ")?;
        let span = frequency(lines[6], "SPAN ")?;
        (center - span / 2.0, center + span / 2.0)
    };
    let mut m = Metadata {
        start,
        stop,
        sweep_seconds: 0.0,
        reference: labeled(lines[0], "REF ", " dBm")?,
        division: labeled(lines[2], "", " dB/DIV")?,
        range: labeled(lines[3], "RANGE ", " dBm")?,
        rbw: frequency(lines[7], "RBW ")?,
        vbw: frequency(lines[8], "VBW ")?,
    };
    let sweep = lines[9].trim().strip_prefix("ST ").ok_or_else(malformed)?;
    let (n, unit) = sweep.rsplit_once(' ').ok_or_else(malformed)?;
    let seconds = decimal(n)?
        * match unit {
            "SEC" => 1.0,
            "MIN" => 60.0,
            "HR" | "HRS" => 3600.0,
            _ => return Err(malformed()),
        };
    m.sweep_seconds = seconds;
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
        || m.reference < m.range - 100.0
        || m.reference > m.range + 10.0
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
                state.tracking_offset = None;
            }
            DeviceClear => {
                *state = State::default();
            }
            SpectrumAnalyzerSetTrackingOffset { hz } => {
                state.tracking_offset = Some(*hz);
                state.pending = false;
            }
            SpectrumAnalyzerSingleSweep => state.pending = true,
            SpectrumAnalyzerWaitOpc => state.pending = false,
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
            && !matches!(r, SpectrumAnalyzerWaitOpc | DeviceClear | Reset)
        {
            return Some(Err(bad()));
        }
        let result = (|| {
            let mut commands = Vec::<String>::new();
            match r {
                SpectrumAnalyzerSetRefLevel { dbm } => {
                    if !dbm.is_finite()
                        || !(-140.0..=50.0).contains(dbm)
                        || *dbm != (*dbm * 10.0).round() / 10.0
                    {
                        return Err(bad());
                    }
                    return Ok(vec![
                        status(),
                        raw("D7,T4", Check::RefGuard(*dbm), 173),
                        Step::Write(format!("RL{dbm:.1}DM")),
                        status(),
                        raw("D7,T4", Check::RefActual(*dbm), 173),
                    ]);
                }
                SpectrumAnalyzerMarkerX | SpectrumAnalyzerMarkerY | SpectrumAnalyzerMarkerPeak => {
                    let mut steps = vec![
                        status(),
                        Step::Write("DG".into()),
                        Step::Write("OF0".into()),
                        Step::Write("NL0".into()),
                        Step::Write("CN0".into()),
                        Step::Write("CL".into()),
                        raw("D7,T4", Check::Units, 173),
                    ];
                    if matches!(r, SpectrumAnalyzerMarkerPeak) {
                        steps.push(Step::Write("SP".into()));
                    } else {
                        steps.push(Step::Query(
                            "D2,T6".into(),
                            Check::Scalar(if matches!(r, SpectrumAnalyzerMarkerX) {
                                Unit::Hertz
                            } else {
                                Unit::Dbm
                            }),
                        ));
                    }
                    steps.push(status());
                    return Ok(steps);
                }
                SpectrumAnalyzerSetCenterFrequency { hz: v } => {
                    commands.push(format!("CF{}HZ", integer_hz(*v)?))
                }
                SpectrumAnalyzerSetSpan { hz: v } => {
                    commands.push(format!("FS{}HZ", integer_hz(*v)?))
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
                        1_000_000.0 => {
                            if self.state.lock().unwrap().calibration.is_none() {
                                return Err(bad());
                            }
                            "I1"
                        }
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
                    if self.state.lock().unwrap().calibration.is_none() {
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
                SpectrumAnalyzerSingleSweep => return Ok(start()),
                SpectrumAnalyzerWaitOpc => {
                    if !self.state.lock().unwrap().pending {
                        return Err(bad());
                    }
                    return Ok(vec![
                        poll(self.sweep_timeout),
                        Step::Write("CC".into()),
                        capture_status(),
                    ]);
                }
                SpectrumAnalyzerFetchTrace => {
                    let state = self.state.lock().unwrap();
                    if state.input.is_none() || state.calibration.is_none() {
                        return Err(bad());
                    }
                    drop(state);
                    let mut s = start();
                    s.extend([
                        poll(self.sweep_timeout),
                        Step::Write("CC".into()),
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
                        poll(self.sweep_timeout),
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
            s.extend(commands.into_iter().map(Step::Write));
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
            Check::RefGuard(target) => {
                let m = metadata(b)?;
                if target < m.range - 100.0 || target > m.range + 10.0 {
                    return Err(bad());
                }
            }
            Check::RefActual(target) => {
                if metadata(b)?.reference != target {
                    return Err(device());
                }
            }
            Check::Setting(op, a, z) => {
                let m = metadata(b)?;
                let valid = match op {
                    CatalogOperation::SpectrumAnalyzerSetStartFrequency => m.start == a,
                    CatalogOperation::SpectrumAnalyzerSetStopFrequency => m.stop == a,
                    CatalogOperation::SpectrumAnalyzerSetFrequencyRange => {
                        m.start == a && m.stop == z
                    }
                    CatalogOperation::SpectrumAnalyzerSetCenterFrequency => {
                        (m.start + m.stop) / 2.0 == a
                    }
                    CatalogOperation::SpectrumAnalyzerSetSpan => m.stop - m.start == a,
                    CatalogOperation::SpectrumAnalyzerSetRbw => m.rbw == a,
                    CatalogOperation::SpectrumAnalyzerSetVbw => m.vbw == a,
                    CatalogOperation::SpectrumAnalyzerSetVerticalScale => m.division == a,
                    CatalogOperation::SpectrumAnalyzerSetInputRange => {
                        let nominal = -30.0 + 5.0 * a;
                        let shifted = if s.input == Some(1_000_000.0) && s.calibration == Some(75.0)
                        {
                            nominal - 1.8
                        } else {
                            nominal
                        };
                        m.range == shifted
                    }
                    _ => false,
                };
                if !valid {
                    return Err(device());
                }
            }
            Check::Units => {
                metadata(b)?;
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
            Check::Before => {
                s.before = Some(metadata(b)?);
                s.captured = None;
                s.amplitudes.clear();
            }
            Check::Metadata => {
                let m = metadata(b)?;
                if Some(&m) != s.before.as_ref() || m.stop <= m.start {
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
                let step = (m.stop - m.start) / 1000.0;
                let mut f: Vec<_> = (0..1001).map(|i| m.start + f64::from(i) * step).collect();
                f[1000] = m.stop;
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
            Check::Scalar(_) => return Err(malformed()),
        }
        Ok(None)
    }
}
