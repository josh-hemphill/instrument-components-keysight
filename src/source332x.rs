//! Model-aware 33210A/33220A programming without APPL or implicit output enable.
use crate::message_backend::{self as tx, error, Engine, Step};
use instrument_api::{catalog::*, *};
use instrument_scpi::Connector;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

/// The finite catalog value that selects the 33210A/33220A high-impedance load setting.
pub const HIGH_IMPEDANCE_LOAD_OHMS: f64 = 9.9e37;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Agilent33210A,
    Agilent33220A,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commissioning {
    Unknown,
    NormalModeOutputProgrammingAuthorized,
}
#[derive(Clone, Debug)]
pub struct Binding {
    pub endpoint: Endpoint,
    pub commissioning: Commissioning,
    pub arbitrary_option_002: bool,
}
#[derive(Clone)]
pub struct Factory {
    model: Model,
    routes: BTreeMap<(String, String), bool>,
    connector: Arc<dyn Connector>,
    #[cfg(feature = "async")]
    native: Option<Arc<dyn instrument_scpi::AsyncConnector>>,
}
fn bad() -> DriverError {
    error(
        ErrorKind::InvalidArgument,
        "Setting outside model-qualified source contract",
    )
}
fn parse() -> DriverError {
    error(ErrorKind::Parse, "Malformed source reply")
}
fn device() -> DriverError {
    error(
        ErrorKind::Device,
        "Source rejected setting or live guard failed",
    )
}
fn operations() -> BTreeSet<Operation> {
    use CatalogOperation::*;
    [
        FunctionGeneratorSetWaveform,
        FunctionGeneratorSetFrequency,
        FunctionGeneratorSetAmplitude,
        FunctionGeneratorProgramAmplitude,
        FunctionGeneratorSetAmplitudeUnit,
        FunctionGeneratorReadAmplitude,
        FunctionGeneratorSetOffset,
        FunctionGeneratorReadOffset,
        FunctionGeneratorReadFrequency,
        FunctionGeneratorSetLoad,
        FunctionGeneratorOutputEnable,
        FunctionGeneratorSetDutyCycle,
        FunctionGeneratorSetPulseWidth,
        FunctionGeneratorSetPulseTransition,
        FunctionGeneratorSetPulseDutyCycle,
        FunctionGeneratorSetPulseHold,
        FunctionGeneratorReadPulseWidth,
        FunctionGeneratorSetRampSymmetry,
        FunctionGeneratorReadRampSymmetry,
        FunctionGeneratorSetSyncOutput,
        FunctionGeneratorSetOutputInverted,
        FunctionGeneratorSetBurstCount,
        FunctionGeneratorSetBurstState,
        FunctionGeneratorSetBurstTriggerSource,
        ClearStatus,
        Reset,
        QueryIdentity,
        DeviceClear,
        AbortAndReset,
    ]
    .into_iter()
    .map(Operation::Catalog)
    .collect()
}
fn valid_endpoint(endpoint: &Endpoint) -> bool {
    endpoint.scheme.is_ascii()
        && endpoint.scheme.trim().eq_ignore_ascii_case("scpi")
        && !endpoint.address.trim().is_empty()
}
impl Factory {
    pub fn new(
        model: Model,
        bindings: Vec<Binding>,
        connector: Arc<dyn Connector>,
    ) -> Result<Self> {
        if bindings.is_empty() || bindings.len() > 4096 {
            return Err(bad());
        }
        let mut routes = BTreeMap::new();
        for b in bindings {
            if !valid_endpoint(&b.endpoint)
                || b.commissioning != Commissioning::NormalModeOutputProgrammingAuthorized
                || routes
                    .insert(tx::endpoint_key(&b.endpoint), b.arbitrary_option_002)
                    .is_some()
            {
                return Err(bad());
            }
        }
        Ok(Self {
            model,
            routes,
            connector,
            #[cfg(feature = "async")]
            native: None,
        })
    }
    #[cfg(feature = "async")]
    pub fn with_native_connector(mut self, c: Arc<dyn instrument_scpi::AsyncConnector>) -> Self {
        self.native = Some(c);
        self
    }
    fn selected(&self, c: &OpenContext<'_>) -> Result<Core> {
        if !valid_endpoint(&c.candidate.endpoint) {
            return Err(bad());
        }
        let arb = *self
            .routes
            .get(&tx::endpoint_key(&c.candidate.endpoint))
            .ok_or_else(bad)?;
        if !c.required.is_subset(&operations()) {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "Source operation unavailable",
            ));
        }
        Ok(Core {
            model: self.model,
            arb,
            state: Mutex::new(State::default()),
        })
    }
}
impl instrument_scpi::ScpiFactoryInspection for Factory {
    fn inspect_operations(
        &self,
        context: &OpenContext<'_>,
        declared: instrument_scpi::MessageCapabilities,
    ) -> Result<BTreeSet<Operation>> {
        instrument_scpi::procedural::inspect_operations(
            &self.selected(context)?,
            declared,
            context.required,
        )
    }
}
impl DriverFactory for Factory {
    fn descriptor(&self) -> DriverDescriptor {
        let model = if self.model == Model::Agilent33210A {
            "33210A"
        } else {
            "33220A"
        };
        DriverDescriptor {
            id: format!("keysight.{}", model.to_ascii_lowercase()),
            contract_major: CONTRACT_MAJOR,
            rules: [
                "Agilent Technologies",
                "Keysight Technologies",
                "Agilent",
                "Keysight",
            ]
            .into_iter()
            .map(|m| MatchRule::ExactIdentity {
                scheme: "scpi".into(),
                manufacturer: m.into(),
                model: model.into(),
            })
            .collect(),
            operations: operations(),
        }
    }
    fn execution_modes(&self) -> BTreeSet<ExecutionMode> {
        #[cfg(feature = "async")]
        let native = self.native.is_some();
        #[cfg(not(feature = "async"))]
        let native = false;
        tx::modes(native)
    }
    fn open(&self, c: &OpenContext<'_>) -> Result<Box<dyn DeviceBackend>> {
        Ok(Box::new(tx::Device::new(
            self.selected(c)?,
            self.connector.open(c)?,
            c.ownership,
        )))
    }
    #[cfg(feature = "async")]
    fn open_native<'a>(
        &'a self,
        c: &'a OpenContext<'_>,
    ) -> DriverFuture<'a, Box<dyn AsyncDeviceBackend>> {
        Box::pin(async move {
            let core = self.selected(c)?;
            let native = self.native.as_ref().ok_or_else(|| {
                error(
                    ErrorKind::UnsupportedExecutionMode,
                    "Native connector not configured",
                )
            })?;
            Ok(Box::new(tx::AsyncDevice::new(
                core,
                native.open(c).await?,
                c.ownership,
            )) as Box<dyn AsyncDeviceBackend>)
        })
    }
}
#[derive(Default)]
struct State {
    unit: Option<AmplitudeUnit>,
    period: f64,
    offset: Option<f64>,
    amplitude: Option<f64>,
    shape: String,
    hold: String,
    width: f64,
    expected_width: f64,
    edge: f64,
    duty: f64,
    burst_mode: String,
    trigger: String,
    burst_frequency: f64,
    burst_period: f64,
}
struct Core {
    model: Model,
    arb: bool,
    state: Mutex<State>,
}
#[derive(Clone, Copy)]
enum Check {
    Status,
    Identity,
    AmplitudeShape,
    Exact(&'static str),
    Number(Unit),
    AmplitudeUnit,
    Amplitude,
    Bound(f64, bool),
    Realized(f64),
    Programmed(f64, AmplitudeUnit, f64),
    OffsetBefore,
    AmplitudeBefore,
    AmplitudeAfter,
    UnitAfter,
    OffsetAfter,
    Shape(&'static str),
    LoadDbm,
    HighImpedanceLoad,
    Period,
    PulseWidth(f64),
    PulseDuty(f64),
    PulseEdge(f64),
    SquareDuty(f64),
    IfShape(&'static str),
    IfTriggered,
    IfImmediate(bool),
    FrequencyShape(Option<f64>),
    FrequencyRead,
    FrequencyDuty(f64, bool),
    PulseHold,
    WidthBefore,
    FrequencyPulse(f64),
    WidthAfter,
    EdgeAfter,
    ReadPulseEdge,
    ReadPulseWidth,
    BurstMode(bool),
    BurstShape,
    BurstSource,
    BurstFrequency,
    BurstPeriod,
    BurstValidate(Option<u32>, bool),
}
fn real(v: f64) -> String {
    let raw = format!("{v:.16E}");
    let (m, e) = raw.split_once('E').unwrap();
    format!("{m}E{:+03}", e.parse::<i32>().unwrap())
}
fn number(b: &str) -> Result<f64> {
    let v = crate::qualified_scpi::decimal(b)?;
    if !v.is_finite() || v.abs() >= 9e36 {
        return Err(device());
    }
    Ok(v)
}
fn unit(u: AmplitudeUnit) -> &'static str {
    match u {
        AmplitudeUnit::Vpp => "VPP",
        AmplitudeUnit::Vrms => "VRMS",
        AmplitudeUnit::Dbm => "DBM",
    }
}
fn q(m: &str, c: Check) -> Step<Check> {
    Step::Query(m.into(), c)
}
fn status() -> Step<Check> {
    q("*STB?", Check::Status)
}
fn bounds(root: &str, value: f64) -> Vec<Step<Check>> {
    vec![
        q(&format!("{root}? MIN"), Check::Bound(value, true)),
        q(&format!("{root}? MAX"), Check::Bound(value, false)),
    ]
}
fn setter(root: &str, value: f64) -> Vec<Step<Check>> {
    let mut s = bounds(root, value);
    s.extend([
        Step::Write(format!("{root} {}", real(value))),
        q(&format!("{root}?"), Check::Realized(value)),
    ]);
    s
}
fn minimum_width(model: Model, p: f64) -> f64 {
    if p <= 10.0 {
        if model == Model::Agilent33210A {
            40e-9
        } else {
            20e-9
        }
    } else if p < 100.0 {
        200e-9
    } else if p < 1000.0 || model == Model::Agilent33210A {
        2e-6
    } else {
        20e-6
    }
}
fn pulse(model: Model, p: f64, w: f64, e: f64, duty: bool) -> Result<()> {
    let min = minimum_width(model, p);
    let edge_min = if model == Model::Agilent33210A {
        20e-9
    } else {
        5e-9
    };
    let margin = 8.0 * f64::EPSILON * p.abs().max(w.abs()).max(e.abs());
    if !e.is_finite()
        || !(edge_min..=100e-9).contains(&e)
        || !p.is_finite()
        || !(200e-9..=if model == Model::Agilent33210A {
            1000.0
        } else {
            2000.0
        })
            .contains(&p)
    {
        return Err(device());
    }
    if !p.is_finite()
        || !(200e-9..=if model == Model::Agilent33210A {
            1000.0
        } else {
            2000.0
        })
            .contains(&p)
        || !e.is_finite()
        || !(edge_min..=100e-9).contains(&e)
        || !w.is_finite()
        || w < min
        || w > if model == Model::Agilent33210A {
            999.99
        } else {
            1999.99
        }
        || duty && w - min <= margin
        || w - 1.6 * e <= margin
        || p - w - min <= margin
        || p - w - 1.6 * e <= margin
    {
        return Err(bad());
    }
    Ok(())
}
impl Engine for Core {
    type Check = Check;
    fn operations(&self) -> BTreeSet<Operation> {
        operations()
    }
    fn requirements(&self, op: CatalogOperation) -> instrument_scpi::MessageCapabilities {
        instrument_scpi::MessageCapabilities {
            max_body_bytes: if op == CatalogOperation::DeviceClear {
                0
            } else {
                256
            },
            exclusive_session: true,
            addressed_clear: matches!(
                op,
                CatalogOperation::DeviceClear | CatalogOperation::AbortAndReset
            ),
            ..Default::default()
        }
    }
    fn prepare(&self, r: &CatalogRequest) -> Result<Vec<Step<Check>>> {
        use CatalogRequest::*;
        if matches!(r, DeviceClear) {
            return Ok(vec![Step::DeviceClear]);
        }
        if matches!(r, AbortAndReset) {
            return Ok(vec![
                Step::DeviceClear,
                Step::Write("*RST".into()),
                q("*OPC?", Check::Exact("1")),
            ]);
        }
        if matches!(r, Reset) {
            return Ok(vec![
                Step::Write("*RST".into()),
                q("*OPC?", Check::Exact("1")),
            ]);
        }
        let mut s = vec![status()];
        match r {
            FunctionGeneratorSetAmplitude { vpp } => {
                if *vpp <= 0.0 {
                    return Err(bad());
                }
                self.amplitude(&mut s, *vpp, AmplitudeUnit::Vpp, None)?;
            }
            FunctionGeneratorProgramAmplitude {
                value,
                amplitude_unit,
                maximum_error,
            } => self.amplitude(&mut s, *value, *amplitude_unit, Some(*maximum_error))?,
            FunctionGeneratorSetAmplitudeUnit { amplitude_unit } => {
                if *amplitude_unit == AmplitudeUnit::Dbm {
                    s.push(q(":OUTP:LOAD?", Check::LoadDbm));
                }
                s.extend([
                    Step::Write(format!(":VOLT:UNIT {}", unit(*amplitude_unit))),
                    q(":VOLT:UNIT?", Check::Exact(unit(*amplitude_unit))),
                ]);
            }
            FunctionGeneratorReadAmplitude => s.extend([
                q(":VOLT:UNIT?", Check::AmplitudeUnit),
                q(":VOLT?", Check::Amplitude),
            ]),
            FunctionGeneratorSetFrequency { hz } => {
                let scale = if self.model == Model::Agilent33210A {
                    1e3
                } else {
                    1e6
                };
                if *hz != (*hz * scale).round() / scale {
                    return Err(bad());
                }
                s.push(q(":FUNC?", Check::FrequencyShape(Some(*hz))));
                // Native frequency changes may clamp square duty or pulse geometry.
                s.push(q(":BURS:STAT?", Check::Exact("0")));
                s.push(when(
                    Check::IfShape("SQU"),
                    q(":FUNC:SQU:DCYC?", Check::FrequencyDuty(*hz, false)),
                ));
                for step in [
                    q(":PULS:PER?", Check::Period),
                    q(":FUNC:PULS:HOLD?", Check::PulseHold),
                    q(":FUNC:PULS:WIDT?", Check::WidthBefore),
                    q(":FUNC:PULS:TRAN?", Check::FrequencyPulse(*hz)),
                ] {
                    s.push(when(Check::IfShape("PULS"), step));
                }
                s.extend(setter(":FREQ", *hz));
                s.push(when(
                    Check::IfShape("SQU"),
                    q(":FUNC:SQU:DCYC?", Check::FrequencyDuty(*hz, true)),
                ));
                s.push(when(
                    Check::IfShape("PULS"),
                    q(":FUNC:PULS:WIDT?", Check::WidthAfter),
                ));
                s.push(when(
                    Check::IfShape("PULS"),
                    q(":FUNC:PULS:TRAN?", Check::EdgeAfter),
                ));
            }
            FunctionGeneratorReadFrequency => s.extend([
                q(":FUNC?", Check::FrequencyShape(None)),
                q(":FREQ?", Check::FrequencyRead),
            ]),
            FunctionGeneratorSetOffset { volts } => {
                s.extend([
                    q(":VOLT:UNIT?", Check::AmplitudeUnit),
                    q(":VOLT?", Check::AmplitudeBefore),
                ]);
                s.extend(setter(":VOLT:OFFS", *volts));
                s.extend([
                    q(":VOLT:UNIT?", Check::UnitAfter),
                    q(":VOLT?", Check::AmplitudeAfter),
                ]);
            }
            FunctionGeneratorReadOffset => s.push(q(":VOLT:OFFS?", Check::Number(Unit::Volt))),
            FunctionGeneratorSetLoad { ohms } => {
                if *ohms == HIGH_IMPEDANCE_LOAD_OHMS {
                    s.extend([
                        Step::Write(":OUTP:LOAD INF".into()),
                        q(":OUTP:LOAD?", Check::HighImpedanceLoad),
                    ]);
                } else if (1.0..=10000.0).contains(ohms) {
                    s.extend([
                        Step::Write(format!(":OUTP:LOAD {}", real(*ohms))),
                        q(":OUTP:LOAD?", Check::Realized(*ohms)),
                    ]);
                } else {
                    return Err(bad());
                }
            }
            FunctionGeneratorSetWaveform { waveform } => {
                let token = match waveform {
                    Waveform::Sine => "SIN",
                    Waveform::Square => "SQU",
                    Waveform::Ramp => "RAMP",
                    Waveform::Pulse => "PULS",
                    Waveform::Noise => "NOIS",
                    Waveform::Dc => "DC",
                };
                s.extend([
                    Step::Write(format!(":FUNC {token}")),
                    q(":FUNC?", Check::Shape(token)),
                ]);
            }
            FunctionGeneratorSetDutyCycle { percent } => {
                if !(20.0..=80.0).contains(percent) {
                    return Err(bad());
                }
                s.push(q(":FUNC?", Check::Shape("SQU")));
                s.push(q(":FREQ?", Check::SquareDuty(*percent)));
                s.extend(setter(":FUNC:SQU:DCYC", *percent));
            }
            FunctionGeneratorSetRampSymmetry { percent } => {
                if !(0.0..=100.0).contains(percent) {
                    return Err(bad());
                }
                s.push(q(":FUNC?", Check::Shape("RAMP")));
                s.extend(setter(":FUNC:RAMP:SYMM", *percent));
            }
            FunctionGeneratorReadRampSymmetry => {
                s.push(q(":FUNC?", Check::Shape("RAMP")));
                s.push(q(":FUNC:RAMP:SYMM?", Check::Number(Unit::Percent)));
            }
            FunctionGeneratorSetPulseWidth { seconds } => {
                if *seconds <= 0.0 {
                    return Err(bad());
                }
                self.pulse_guards(&mut s);
                s.push(q(":FUNC:PULS:TRAN?", Check::PulseWidth(*seconds)));
                s.extend(setter(":FUNC:PULS:WIDT", *seconds));
            }
            FunctionGeneratorSetPulseDutyCycle { percent } => {
                if !(0.0..100.0).contains(percent) || *percent == 0.0 {
                    return Err(bad());
                }
                self.pulse_guards(&mut s);
                s.push(q(":FUNC:PULS:TRAN?", Check::PulseDuty(*percent)));
                s.extend(setter(":FUNC:PULS:DCYC", *percent));
            }
            FunctionGeneratorSetPulseTransition { seconds } => {
                if !(if self.model == Model::Agilent33210A {
                    20e-9
                } else {
                    5e-9
                }..=100e-9)
                    .contains(seconds)
                {
                    return Err(bad());
                }
                self.pulse_guards(&mut s);
                s.push(q(":FUNC:PULS:WIDT?", Check::PulseEdge(*seconds)));
                s.extend(setter(":FUNC:PULS:TRAN", *seconds));
            }
            FunctionGeneratorReadPulseWidth => {
                self.pulse_guards(&mut s);
                s.extend([
                    q(":FUNC:PULS:TRAN?", Check::ReadPulseEdge),
                    q(":FUNC:PULS:WIDT?", Check::ReadPulseWidth),
                ]);
            }
            FunctionGeneratorSetPulseHold { mode } => {
                let token = match mode {
                    PulseHoldMode::Width => "WIDT",
                    PulseHoldMode::DutyCycle => "DCYC",
                };
                s.extend([
                    q(":FUNC?", Check::Shape("PULS")),
                    Step::Write(format!(":FUNC:PULS:HOLD {token}")),
                    q(":FUNC:PULS:HOLD?", Check::Exact(token)),
                ]);
            }
            FunctionGeneratorOutputEnable { enabled }
            | FunctionGeneratorSetSyncOutput { enabled } => {
                let root = match r {
                    FunctionGeneratorOutputEnable { .. } => ":OUTP",
                    FunctionGeneratorSetSyncOutput { .. } => ":OUTP:SYNC",
                    _ => unreachable!(),
                };
                s.extend([
                    Step::Write(format!("{root} {}", if *enabled { "ON" } else { "OFF" })),
                    q(
                        &format!("{root}?"),
                        Check::Exact(if *enabled { "1" } else { "0" }),
                    ),
                ]);
            }
            FunctionGeneratorSetOutputInverted { inverted } => {
                let t = if *inverted { "INV" } else { "NORM" };
                s.extend([
                    Step::Write(format!(":OUTP:POL {t}")),
                    q(":OUTP:POL?", Check::Exact(t)),
                ]);
            }
            FunctionGeneratorSetBurstCount { count } => {
                if !(1..=50000).contains(count) {
                    return Err(bad());
                }
                self.burst_guards(&mut s, Some(*count), false, false);
                s.extend([
                    Step::Write(format!(":BURS:NCYC {count}")),
                    q(":BURS:NCYC?", Check::Realized(f64::from(*count))),
                ]);
                s.push(when(
                    Check::IfImmediate(false),
                    q(":BURS:INT:PER?", Check::BurstPeriod),
                ));
            }
            FunctionGeneratorSetBurstState { enabled } => {
                if *enabled {
                    self.burst_guards(&mut s, None, false, false);
                }
                s.extend([
                    Step::Write(format!(
                        ":BURS:STAT {}",
                        if *enabled { "ON" } else { "OFF" }
                    )),
                    q(
                        ":BURS:STAT?",
                        Check::Exact(if *enabled { "1" } else { "0" }),
                    ),
                ]);
            }
            FunctionGeneratorSetBurstTriggerSource { source } => {
                let token = match source.as_str() {
                    "IMM" => "IMM",
                    "EXT" => "EXT",
                    "BUS" => "BUS",
                    _ => return Err(bad()),
                };
                self.burst_guards(&mut s, None, token == "IMM", true);
                s.extend([
                    Step::Write(format!(":TRIG:SOUR {token}")),
                    q(":TRIG:SOUR?", Check::Exact(token)),
                ]);
            }
            QueryIdentity => return Ok(vec![q("*IDN?", Check::Identity)]),
            ClearStatus => return Ok(vec![Step::Write("*CLS".into()), status()]),
            Reset => s.push(Step::Write("*RST".into())),
            _ => {
                return Err(error(
                    ErrorKind::UnsupportedOperation,
                    "Unsupported source operation",
                ))
            }
        };
        s.push(status());
        Ok(s)
    }
    fn decode(&self, c: Check, b: &str) -> Result<Option<CatalogReply>> {
        let mut s = self.state.lock().unwrap();
        match c {
            Check::Identity => {
                let fields = b.split(',').collect::<Vec<_>>();
                let expected = if self.model == Model::Agilent33210A {
                    "33210A"
                } else {
                    "33220A"
                };
                if fields.len() != 4
                    || fields.iter().any(|f| f.is_empty())
                    || ![
                        "Agilent Technologies",
                        "Keysight Technologies",
                        "Agilent",
                        "Keysight",
                    ]
                    .iter()
                    .any(|m| m.eq_ignore_ascii_case(fields[0]))
                    || !fields[1].eq_ignore_ascii_case(expected)
                {
                    return Err(parse());
                }
                return Ok(Some(CatalogReply::Identity(DeviceIdentity {
                    manufacturer: fields[0].into(),
                    model: fields[1].into(),
                    serial: fields[2].into(),
                    revision: fields[3].into(),
                })));
            }
            Check::AmplitudeShape => {
                if b == "DC" || b == "USER" && self.model == Model::Agilent33210A && !self.arb {
                    return Err(bad());
                }
                if !["SIN", "SQU", "RAMP", "PULS", "NOIS", "USER"].contains(&b) {
                    return Err(parse());
                }
            }
            Check::AmplitudeBefore => s.amplitude = Some(number(b)?),
            Check::AmplitudeAfter => {
                if Some(number(b)?) != s.amplitude {
                    return Err(device());
                }
            }
            Check::UnitAfter => {
                if !["VPP", "VRMS", "DBM"].contains(&b) {
                    return Err(parse());
                }
                if s.unit.map(unit) != Some(b) {
                    return Err(device());
                }
            }
            Check::OffsetBefore => s.offset = Some(number(b)?),
            Check::OffsetAfter => {
                if Some(number(b)?) != s.offset {
                    return Err(device());
                }
            }
            Check::Programmed(expected, unit, tolerance) => {
                let actual = number(b)?;
                if unit != AmplitudeUnit::Dbm && actual <= 0.0
                    || (actual - expected).abs() > tolerance
                {
                    return Err(device());
                }
                return Ok(Some(CatalogReply::Amplitude(AmplitudeReading {
                    value: actual,
                    unit,
                })));
            }
            Check::Status => {
                let text = b.strip_prefix('+').unwrap_or(b);
                if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(parse());
                }
                let n = text.parse::<u8>().map_err(|_| parse())?;
                if n & 4 != 0 {
                    return Err(bad());
                }
            }
            Check::Exact(t) | Check::Shape(t) => {
                let family: &[&str] = match t {
                    "VPP" | "VRMS" | "DBM" => &["VPP", "VRMS", "DBM"],
                    "0" | "1" => &["0", "1"],
                    "WIDT" | "DCYC" => &["WIDT", "DCYC"],
                    "INV" | "NORM" => &["INV", "NORM"],
                    "IMM" | "EXT" | "BUS" => &["IMM", "EXT", "BUS"],
                    _ => &["SIN", "SQU", "RAMP", "PULS", "NOIS", "DC", "USER"],
                };
                if !family.contains(&b) {
                    return Err(parse());
                }
                if b != t {
                    return Err(bad());
                }
            }
            Check::LoadDbm => {
                let v = crate::qualified_scpi::decimal(b)?;
                if v == HIGH_IMPEDANCE_LOAD_OHMS {
                    return Err(bad());
                }
                if !(1.0..=10000.0).contains(&v) {
                    return Err(device());
                }
            }
            Check::HighImpedanceLoad => {
                if crate::qualified_scpi::decimal(b)? != HIGH_IMPEDANCE_LOAD_OHMS {
                    return Err(device());
                }
            }
            Check::Bound(value, min) => {
                let bound = number(b)?;
                if if min { value < bound } else { value > bound } {
                    return Err(bad());
                }
            }
            Check::Realized(value) => {
                let actual = number(b)?;
                if actual != value {
                    return Err(device());
                }
            }
            Check::Number(unit) => {
                let value = number(b)?;
                if unit == Unit::Percent && !(0.0..=100.0).contains(&value) {
                    return Err(device());
                }
                return Ok(Some(CatalogReply::Quantity(Quantity {
                    value,
                    unit,
                    status: MeasurementStatus::Valid,
                })));
            }
            Check::AmplitudeUnit => {
                s.unit = Some(match b {
                    "VPP" => AmplitudeUnit::Vpp,
                    "VRMS" => AmplitudeUnit::Vrms,
                    "DBM" => AmplitudeUnit::Dbm,
                    _ => return Err(parse()),
                })
            }
            Check::Amplitude => {
                let v = number(b)?;
                let unit = s.unit.ok_or_else(parse)?;
                if unit != AmplitudeUnit::Dbm && v <= 0.0 {
                    return Err(device());
                }
                return Ok(Some(CatalogReply::Amplitude(AmplitudeReading {
                    value: v,
                    unit,
                })));
            }
            Check::FrequencyShape(value) => {
                self.frequency_range(b)?;
                if let Some(v) = value {
                    self.frequency_in(b, v)?;
                }
                s.shape = b.into();
            }
            Check::FrequencyRead => {
                let value = number(b)?;
                self.frequency_in(&s.shape, value).map_err(|_| device())?;
                return Ok(Some(CatalogReply::Quantity(Quantity {
                    value,
                    unit: Unit::Hertz,
                    status: MeasurementStatus::Valid,
                })));
            }
            Check::FrequencyDuty(hz, after) => {
                let value = number(b)?;
                let low = hz
                    <= if self.model == Model::Agilent33210A {
                        5e6
                    } else {
                        1e7
                    };
                if !(if low { 20.0..=80.0 } else { 40.0..=60.0 }).contains(&value) {
                    return Err(bad());
                }
                if after && value != s.duty {
                    return Err(device());
                }
                s.duty = value;
            }
            Check::PulseHold => {
                if !["WIDT", "DCYC"].contains(&b) {
                    return Err(parse());
                }
                s.hold = b.into();
            }
            Check::WidthBefore => s.width = number(b)?,
            Check::FrequencyPulse(hz) => {
                let edge = number(b)?;
                pulse(self.model, s.period, s.width, edge, false).map_err(|_| device())?;
                let period = 1.0 / hz;
                let width = if s.hold == "WIDT" {
                    s.width
                } else {
                    s.width / s.period * period
                };
                pulse(self.model, period, width, edge, s.hold == "DCYC")?;
                if period <= 10.0
                    && (width - (width * 1e8).round() / 1e8).abs()
                        > 8.0 * f64::EPSILON * width.abs()
                {
                    return Err(bad());
                }
                s.expected_width = width;
                s.edge = edge;
            }
            Check::EdgeAfter => {
                if number(b)? != s.edge {
                    return Err(device());
                }
            }
            Check::ReadPulseEdge => s.edge = number(b)?,
            Check::ReadPulseWidth => {
                let value = number(b)?;
                pulse(self.model, s.period, value, s.edge, false).map_err(|_| device())?;
                return Ok(Some(CatalogReply::Quantity(Quantity {
                    value,
                    unit: Unit::Second,
                    status: MeasurementStatus::Valid,
                })));
            }
            Check::WidthAfter => {
                let value = number(b)?;
                if (value - s.expected_width).abs()
                    > 8.0 * f64::EPSILON * value.abs().max(s.expected_width.abs())
                {
                    return Err(device());
                }
            }
            Check::BurstMode(triggered_only) => {
                if !["TRIG", "GAT"].contains(&b) {
                    return Err(parse());
                }
                if triggered_only && b != "TRIG" {
                    return Err(bad());
                }
                s.burst_mode = b.into();
            }
            Check::BurstShape => {
                if !["SIN", "SQU", "RAMP", "PULS", "NOIS", "DC", "USER"].contains(&b) {
                    return Err(parse());
                }
                // Burst waveform applicability differs from continuous output.
                let supported = ["SIN", "SQU", "RAMP"].contains(&b)
                    || self.model == Model::Agilent33220A
                        && (["PULS", "USER"].contains(&b) || b == "NOIS" && s.burst_mode == "GAT");
                if !supported {
                    return Err(bad());
                }
                if b != "NOIS" {
                    self.frequency_range(b)?;
                }
                s.shape = b.into();
            }
            Check::BurstSource => {
                if !["IMM", "BUS", "EXT"].contains(&b) {
                    return Err(parse());
                }
                s.trigger = b.into();
            }
            Check::BurstFrequency => {
                let f = number(b)?;
                self.frequency_in(&s.shape, f).map_err(|_| device())?;
                s.burst_frequency = f;
            }
            Check::BurstPeriod => {
                let value = number(b)?;
                if !(1e-6..=500.0).contains(&value) {
                    return Err(device());
                }
                if s.burst_period != 0.0 && value != s.burst_period {
                    return Err(device());
                }
                s.burst_period = value;
            }
            Check::BurstValidate(requested, immediate) => {
                let native = crate::qualified_scpi::decimal(b)?;
                let count = if let Some(v) = requested {
                    Some(f64::from(v))
                } else if native == 9.9e37 {
                    None
                } else {
                    Some(native)
                };
                if native != 9.9e37 && (!(1.0..=50000.0).contains(&native) || native.fract() != 0.0)
                {
                    return Err(device());
                }
                if immediate && count.is_none() {
                    return Err(bad());
                }
                if s.burst_mode == "TRIG" {
                    if let Some(n) = count {
                        if ["SIN", "SQU"].contains(&s.shape.as_str())
                            && s.burst_frequency
                                > if self.model == Model::Agilent33210A {
                                    3e6
                                } else {
                                    6e6
                                }
                        {
                            return Err(bad());
                        }
                        if (immediate || s.trigger == "IMM")
                            && (s.burst_frequency < 0.002001
                                || s.burst_period <= n / s.burst_frequency + 200e-9)
                        {
                            return Err(bad());
                        }
                    }
                }
            }
            Check::IfShape(_) | Check::IfTriggered | Check::IfImmediate(_) => return Err(parse()),
            Check::Period => s.period = number(b)?,
            Check::PulseWidth(v) => {
                if s.period <= 10.0 && v != (v * 1e8).round() / 1e8 {
                    return Err(bad());
                }
                pulse(self.model, s.period, v, number(b)?, false)?;
            }
            Check::PulseDuty(v) => {
                pulse(self.model, s.period, s.period * v / 100.0, number(b)?, true)?
            }
            Check::PulseEdge(v) => pulse(self.model, s.period, number(b)?, v, false)?,
            Check::SquareDuty(v) => {
                let f = number(b)?;
                self.frequency_in("SQU", f).map_err(|_| device())?;
                let (a, z) = if f
                    <= if self.model == Model::Agilent33210A {
                        5e6
                    } else {
                        1e7
                    } {
                    (20.0, 80.0)
                } else {
                    (40.0, 60.0)
                };
                if !(a..=z).contains(&v) {
                    return Err(bad());
                }
            }
        }
        Ok(None)
    }
    fn should_run(&self, condition: &Check) -> Result<bool> {
        let s = self.state.lock().unwrap();
        Ok(match condition {
            Check::IfShape(shape) => s.shape == *shape,
            Check::IfTriggered => s.burst_mode == "TRIG",
            Check::IfImmediate(force) => s.burst_mode == "TRIG" && (*force || s.trigger == "IMM"),
            _ => return Err(parse()),
        })
    }
    fn begin(&mut self, _: &CatalogRequest) {
        *self.state.lock().unwrap() = State::default();
    }
}
fn when(condition: Check, step: Step<Check>) -> Step<Check> {
    Step::When {
        condition,
        step: Box::new(step),
    }
}
impl Core {
    fn frequency_range(&self, shape: &str) -> Result<(f64, f64)> {
        let ten = self.model == Model::Agilent33210A;
        Ok(match shape {
            "SIN" | "SQU" => (if ten { 0.001 } else { 1e-6 }, if ten { 1e7 } else { 2e7 }),
            "RAMP" => (if ten { 0.001 } else { 1e-6 }, if ten { 1e5 } else { 2e5 }),
            "PULS" => (if ten { 0.001 } else { 0.0005 }, 5e6),
            "USER" if !ten || self.arb => {
                (if ten { 0.001 } else { 1e-6 }, if ten { 3e6 } else { 6e6 })
            }
            "DC" | "NOIS" | "USER" => return Err(bad()),
            _ => return Err(parse()),
        })
    }
    fn frequency_in(&self, shape: &str, value: f64) -> Result<()> {
        let (min, max) = self.frequency_range(shape)?;
        if !(min..=max).contains(&value) {
            return Err(bad());
        }
        Ok(())
    }
    fn burst_guards(
        &self,
        s: &mut Vec<Step<Check>>,
        count: Option<u32>,
        immediate: bool,
        triggered_only: bool,
    ) {
        s.extend([
            q(":BURS:MODE?", Check::BurstMode(triggered_only)),
            q(":FUNC?", Check::BurstShape),
            q(":TRIG:SOUR?", Check::BurstSource),
            when(Check::IfTriggered, q(":FREQ?", Check::BurstFrequency)),
            when(
                Check::IfImmediate(immediate),
                q(":BURS:INT:PER?", Check::BurstPeriod),
            ),
            q(":BURS:NCYC?", Check::BurstValidate(count, immediate)),
        ]);
    }
    fn amplitude(
        &self,
        s: &mut Vec<Step<Check>>,
        v: f64,
        u: AmplitudeUnit,
        tolerance: Option<f64>,
    ) -> Result<()> {
        if !v.is_finite() || u != AmplitudeUnit::Dbm && v <= 0.0 {
            return Err(bad());
        }
        if u == AmplitudeUnit::Dbm {
            s.push(q(":OUTP:LOAD?", Check::LoadDbm));
        }
        s.extend([
            q(":FUNC?", Check::AmplitudeShape),
            q(":VOLT:UNIT?", Check::Exact(unit(u))),
        ]);
        s.push(q(":VOLT:OFFS?", Check::OffsetBefore));
        s.extend(bounds(":VOLT", v));
        s.extend([
            Step::Write(format!(":VOLT {} {}", real(v), unit(u))),
            q(
                ":VOLT?",
                if let Some(tolerance) = tolerance {
                    Check::Programmed(v, u, tolerance)
                } else {
                    Check::Realized(v)
                },
            ),
            q(":VOLT:OFFS?", Check::OffsetAfter),
        ]);
        Ok(())
    }
    fn pulse_guards(&self, s: &mut Vec<Step<Check>>) {
        s.extend([
            q(":FUNC?", Check::Shape("PULS")),
            q(":PULS:PER?", Check::Period),
        ]);
    }
}
