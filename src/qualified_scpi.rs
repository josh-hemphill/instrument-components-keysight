//! Explicitly commissioned, own-model scalar subsets. No discovery or implicit reset.
use crate::message_backend::{self as tx, error, Engine, Step};
use instrument_api::{catalog::*, *};
use instrument_scpi::Connector;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Agilent34401A,
    Agilent33120A,
    Agilent53132A,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commissioning {
    Unknown,
    GpibScpiConfirmed,
    GpibScpiRevision2Confirmed,
    ContinuousSine50OhmVppOutputChangesAuthorized,
}
#[derive(Clone, Debug)]
pub struct Binding {
    pub endpoint: Endpoint,
    pub commissioning: Commissioning,
}
#[derive(Clone)]
pub struct Factory {
    model: Model,
    routes: BTreeSet<(String, String)>,
    revision2: BTreeSet<(String, String)>,
    connector: Arc<dyn Connector>,
    #[cfg(feature = "async")]
    native: Option<Arc<dyn instrument_scpi::AsyncConnector>>,
}
fn endpoint(endpoint: &Endpoint) -> Result<()> {
    if !endpoint.scheme.is_ascii()
        || !endpoint.scheme.trim().eq_ignore_ascii_case("scpi")
        || endpoint.address.trim().is_empty()
    {
        return Err(error(
            ErrorKind::InvalidArgument,
            "Commissioned nonempty scpi endpoint required",
        ));
    }
    Ok(())
}
impl Model {
    fn identity(self) -> (&'static str, &'static str) {
        match self {
            Self::Agilent34401A => ("keysight.34401a", "34401A"),
            Self::Agilent33120A => ("keysight.33120a", "33120A"),
            Self::Agilent53132A => ("keysight.53132a", "53132A"),
        }
    }
    fn operations(self) -> BTreeSet<Operation> {
        use CatalogOperation::*;
        let values: &[CatalogOperation] = match self {
            Self::Agilent34401A => &[
                DmmMeasureVoltageDc,
                DmmMeasureVoltageAc,
                DmmMeasureCurrentDc,
                DmmMeasureCurrentAc,
                DmmMeasureResistance,
                DmmMeasureResistance2Wire,
                DmmMeasureResistance4Wire,
                DmmConfigureVoltageDcIntegration,
                DmmConfigureVoltageAcBandwidth,
                DmmRead,
                DmmFetch,
                DmmInitiate,
                DmmArmImmediate,
                DmmReadNplc,
                DmmReadAcBandwidth,
                DmmSetAutoZero,
                DmmReadAutoZero,
                DmmSetDisplayEnabled,
                DmmReadDisplayEnabled,
                DmmSetMathEnabled,
                DmmReadMathEnabled,
                DmmBeginVoltageDcPolling,
                DmmPollVoltageDc,
                DmmEndVoltageDcPolling,
                Abort,
                AbortAndReset,
                DeviceClear,
                Reset,
                ClearStatus,
            ],
            Self::Agilent33120A => &[
                FunctionGeneratorSetFrequency,
                FunctionGeneratorSetAmplitude,
                FunctionGeneratorSetOffset,
                FunctionGeneratorReadFrequency,
            ],
            Self::Agilent53132A => &[
                CounterSelectChannel,
                CounterSetGateTime,
                CounterMeasureFrequency,
                CounterMeasurePeriod,
                CounterConfigureInput,
                CounterMeasureTimeInterval,
                CounterSetTimeIntervalStopDelay,
                CounterSetRelativeTriggerLevel,
                Reset,
                ClearStatus,
                DeviceClear,
                Abort,
                AbortAndReset,
            ],
        };
        values.iter().copied().map(Operation::Catalog).collect()
    }
}
impl Factory {
    /// Register a commissioned HP/Agilent 33120A for continuous sine at 50 ohms and Vpp.
    /// Configuration writes can change the always-connected output.
    pub fn for_33120a(bindings: Vec<Binding>, connector: Arc<dyn Connector>) -> Result<Self> {
        Self::new(Model::Agilent33120A, bindings, connector)
    }

    pub fn new(
        model: Model,
        bindings: Vec<Binding>,
        connector: Arc<dyn Connector>,
    ) -> Result<Self> {
        if bindings.is_empty() || bindings.len() > 4096 {
            return Err(error(ErrorKind::InvalidArgument, "Bind 1..4096 endpoints"));
        }
        let expected = if model == Model::Agilent33120A {
            Commissioning::ContinuousSine50OhmVppOutputChangesAuthorized
        } else {
            Commissioning::GpibScpiConfirmed
        };
        let mut routes = BTreeSet::new();
        let mut revision2 = BTreeSet::new();
        for binding in bindings {
            endpoint(&binding.endpoint)?;
            if binding.commissioning != expected
                && !(model == Model::Agilent34401A
                    && binding.commissioning == Commissioning::GpibScpiRevision2Confirmed)
                || !routes.insert(tx::endpoint_key(&binding.endpoint))
            {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "Explicit matching commissioning and unique endpoints required",
                ));
            }
            if binding.commissioning == Commissioning::GpibScpiRevision2Confirmed {
                revision2.insert(tx::endpoint_key(&binding.endpoint));
            }
        }
        Ok(Self {
            model,
            routes,
            revision2,
            connector,
            #[cfg(feature = "async")]
            native: None,
        })
    }
    #[cfg(feature = "async")]
    pub fn with_native_connector(
        mut self,
        connector: Arc<dyn instrument_scpi::AsyncConnector>,
    ) -> Self {
        self.native = Some(connector);
        self
    }
    fn selected(&self, context: &OpenContext<'_>) -> Result<Core> {
        endpoint(&context.candidate.endpoint)?;
        if !self
            .routes
            .contains(&tx::endpoint_key(&context.candidate.endpoint))
        {
            return Err(error(
                ErrorKind::InvalidArgument,
                "Unbound commissioned endpoint",
            ));
        }
        if !context.required.is_subset(&self.model.operations()) {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "Required operation unavailable",
            ));
        }
        Ok(Core {
            model: self.model,
            channel: 1,
            gate_ticks: 10_000,
            interval_stop_ticks: None,
            revision2: self
                .revision2
                .contains(&tx::endpoint_key(&context.candidate.endpoint)),
            dmm_unit: None,
            dmm_configuration: None,
            pending: false,
            continuous: false,
            inputs: std::collections::BTreeMap::new(),
            relative: Default::default(),
            fast_poll: false,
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
        let (id, model) = self.model.identity();
        let aliases: &[&str] = if self.model == Model::Agilent33120A {
            &["HP", "HEWLETT-PACKARD", "Agilent Technologies"]
        } else {
            &[
                "HP",
                "HEWLETT-PACKARD",
                "Agilent Technologies",
                "Keysight Technologies",
            ]
        };
        DriverDescriptor {
            id: id.into(),
            contract_major: CONTRACT_MAJOR,
            rules: aliases
                .iter()
                .map(|m| MatchRule::ExactIdentity {
                    scheme: "scpi".into(),
                    manufacturer: (*m).into(),
                    model: model.into(),
                })
                .collect(),
            operations: self.model.operations(),
        }
    }
    fn execution_modes(&self) -> BTreeSet<ExecutionMode> {
        #[cfg(feature = "async")]
        let native = self.native.is_some();
        #[cfg(not(feature = "async"))]
        let native = false;
        tx::modes(native)
    }
    fn open(&self, context: &OpenContext<'_>) -> Result<Box<dyn DeviceBackend>> {
        let core = self.selected(context)?;
        Ok(Box::new(tx::Device::new(
            core,
            self.connector.open(context)?,
            context.ownership,
        )))
    }
    #[cfg(feature = "async")]
    fn open_native<'a>(
        &'a self,
        context: &'a OpenContext<'_>,
    ) -> DriverFuture<'a, Box<dyn AsyncDeviceBackend>> {
        Box::pin(async move {
            let core = self.selected(context)?;
            let native = self.native.as_ref().ok_or_else(|| {
                error(
                    ErrorKind::UnsupportedExecutionMode,
                    "Native connector not configured",
                )
            })?;
            Ok(Box::new(tx::AsyncDevice::new(
                core,
                native.open(context).await?,
                context.ownership,
            )) as Box<dyn AsyncDeviceBackend>)
        })
    }
}

// Same standard E11 algorithm qualified by the native HP counter's midpoint vectors.
pub(crate) fn real12(value: f64) -> String {
    let raw = format!("{value:.11E}");
    let (m, e) = raw.split_once('E').expect("scientific formatter");
    format!("{m}E{:+03}", e.parse::<i32>().expect("scientific exponent"))
}
pub(crate) fn decimal(body: &str) -> Result<f64> {
    let bytes = body.as_bytes();
    let mut i = 0;
    if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let start = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if i == start {
        return Err(error(ErrorKind::Parse, "Expected decimal digits"));
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return Err(error(ErrorKind::Parse, "Fraction digits required"));
        }
    }
    if matches!(bytes.get(i), Some(b'E') | Some(b'e')) {
        i += 1;
        if matches!(bytes.get(i), Some(b'+') | Some(b'-')) {
            i += 1;
        }
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return Err(error(ErrorKind::Parse, "Exponent digits required"));
        }
    }
    if i != bytes.len() {
        return Err(error(ErrorKind::Parse, "Unexpected scalar payload"));
    }
    body.parse::<f64>()
        .ok()
        .filter(|v| {
            v.is_finite()
                && (*v != 0.0
                    || !body
                        .split(['E', 'e'])
                        .next()
                        .unwrap_or(body)
                        .bytes()
                        .any(|b| matches!(b, b'1'..=b'9')))
        })
        .ok_or_else(|| error(ErrorKind::Parse, "Nonfinite scalar or nonzero underflow"))
}
fn bounded(body: &str) -> Result<f64> {
    let value = decimal(body)?;
    if value.abs() >= 1e30 {
        return Err(error(ErrorKind::Parse, "Implausible scalar"));
    }
    Ok(value)
}
fn quantity(value: f64, unit: Unit) -> Option<CatalogReply> {
    Some(CatalogReply::Quantity(Quantity {
        value,
        unit,
        status: MeasurementStatus::Valid,
    }))
}
fn within(value: f64, min: f64, max: f64) -> bool {
    value.is_finite() && (min..=max).contains(&value)
}
fn pair(vpp: f64, offset: f64) -> bool {
    offset.abs() + vpp / 2.0 <= 5.0 && offset.abs() <= 2.0 * vpp
}
// Integer::is_multiple_of is newer than the SDK Rust 1.85 baseline.
#[allow(clippy::manual_is_multiple_of)]
fn gate_ticks(seconds: f64) -> Result<u32> {
    if within(seconds, 0.001, 1000.0) {
        let ticks = (seconds * 100_000.0).round() as u32;
        if seconds == f64::from(ticks) / 100_000.0 && (ticks < 10_000 || ticks % 100 == 0) {
            return Ok(ticks);
        }
    }
    Err(error(
        ErrorKind::InvalidArgument,
        "Gate requires 10-us steps below 100 ms and 1-ms steps from 100 ms to 1000 s",
    ))
}
fn interval_ticks(seconds: f64) -> Result<u32> {
    if seconds > 10.0 {
        return Err(error(
            ErrorKind::InvalidArgument,
            "TINT stop holdoff must be 1 ms..10 s",
        ));
    }
    gate_ticks(seconds)
}
#[allow(clippy::manual_is_multiple_of)]
fn gate_text(ticks: u32) -> String {
    if ticks % 100 == 0 {
        format!("{}.{:03}", ticks / 100_000, ticks % 100_000 / 100)
    } else {
        format!("{}.{:05}", ticks / 100_000, ticks % 100_000)
    }
}
struct Core {
    model: Model,
    channel: u32,
    gate_ticks: u32,
    interval_stop_ticks: Option<u32>,
    revision2: bool,
    dmm_unit: Option<Unit>,
    dmm_configuration: Option<CatalogRequest>,
    pending: bool,
    continuous: bool,
    inputs: std::collections::BTreeMap<u32, CatalogRequest>,
    relative: std::collections::BTreeMap<u32, f64>,
    fast_poll: bool,
}
enum Check {
    Boolean,
    AdmissionZero,
    ExpectedBoolean(bool),
    RoutedInput(f64),
    AutoZeroFunction,
    Dmm(Unit),
    Interval,
    Exact(f64),
    Text(&'static str),
    Nplc,
    Bandwidth,
    Errors,
    CounterIdle,
    Counter(Unit),
    Shape,
    Load,
    Vpp,
    Disabled,
    Frequency,
    OffsetForAmplitude(f64, f64),
    AmplitudeForOffset(f64, f64),
}
fn guards() -> Vec<Step<Check>> {
    let mut steps = vec![
        Step::Query(":FUNC:SHAP?".into(), Check::Shape),
        Step::Query(":OUTP:LOAD?".into(), Check::Load),
        Step::Query(":VOLT:UNIT?".into(), Check::Vpp),
    ];
    for command in [
        ":AM:STAT?",
        ":FM:STAT?",
        ":BM:STAT?",
        ":FSK:STAT?",
        ":SWE:STAT?",
    ] {
        steps.push(Step::Query(command.into(), Check::Disabled));
    }
    steps
}
impl Engine for Core {
    type Check = Check;
    fn operations(&self) -> BTreeSet<Operation> {
        self.model.operations()
    }
    fn prepare(&self, request: &CatalogRequest) -> Result<Vec<Step<Check>>> {
        if !self
            .operations()
            .contains(&Operation::Catalog(request.operation()))
        {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "Operation outside qualified subset",
            ));
        }
        use CatalogRequest::*;
        if matches!(self.model, Model::Agilent34401A | Model::Agilent53132A) {
            if matches!(request, DeviceClear | AbortAndReset)
                || self.model == Model::Agilent34401A && matches!(request, Abort)
            {
                return Ok(if matches!(request, AbortAndReset) {
                    {
                        let mut steps = vec![Step::DeviceClear, Step::Write("*RST".into())];
                        steps.extend(self.reset_guards());
                        steps
                    }
                } else {
                    vec![Step::DeviceClear]
                });
            }
            if self.model == Model::Agilent34401A
                && (self.continuous || self.pending)
                && !matches!(request, DmmFetch)
            {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "abort active acquisition before other operations",
                ));
            }
            if self.model == Model::Agilent34401A
                && self.fast_poll
                && matches!(request, ClearStatus)
            {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "end exclusive DC polling before clearing status",
                ));
            }
            if matches!(request, ClearStatus) {
                return Ok(vec![Step::Write("*CLS".into())]);
            }
            if matches!(request, Reset) {
                let mut steps = vec![Step::Write("*RST".into())];
                steps.extend(self.reset_guards());
                return Ok(steps);
            }
        }
        if self.model == Model::Agilent34401A {
            if self.fast_poll && !matches!(request, DmmPollVoltageDc | DmmEndVoltageDcPolling) {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "end exclusive DC polling before other operations",
                ));
            }
            match request {
                DmmPollVoltageDc => {
                    if !self.fast_poll {
                        return Err(error(
                            ErrorKind::InvalidArgument,
                            "begin exclusive DC polling first",
                        ));
                    }
                    return Ok(vec![Step::MutatingQuery(
                        ":READ?".into(),
                        Check::Dmm(Unit::Volt),
                    )]);
                }
                DmmEndVoltageDcPolling => return Ok(vec![]),
                DmmBeginVoltageDcPolling {
                    exclusive_control,
                    zero_trigger_delay,
                } => {
                    if !exclusive_control
                        || !zero_trigger_delay
                        || !matches!(
                            self.dmm_configuration,
                            Some(DmmConfigureVoltageDcIntegration { range: Some(_), .. })
                        )
                    {
                        return Err(error(ErrorKind::InvalidArgument,"explicit exclusive control, zero-delay opt-in and fixed DC setup required"));
                    }
                    let mut steps = self.dmm_guards()?;
                    steps.extend([
                        Step::Query(":ZERO:AUTO?".into(), Check::AdmissionZero),
                        Step::Query(":SYST:ERR?".into(), Check::Errors),
                        Step::Write(":TRIG:DEL:AUTO OFF".into()),
                        Step::Write(":TRIG:DEL 0".into()),
                    ]);
                    steps.extend(self.finite_dmm());
                    steps.extend([
                        Step::Query(":TRIG:DEL:AUTO?".into(), Check::ExpectedBoolean(false)),
                        Step::Query(":TRIG:DEL?".into(), Check::Exact(0.0)),
                        Step::Query(":SYST:ERR?".into(), Check::Errors),
                    ]);
                    return Ok(steps);
                }
                DmmSetAutoZero { mode } => {
                    return Ok(vec![
                        Step::Query(":FUNC?".into(), Check::AutoZeroFunction),
                        Step::Write(format!(
                            ":ZERO:AUTO {}",
                            match mode {
                                AutoZeroMode::Off => "OFF",
                                AutoZeroMode::On => "ON",
                                AutoZeroMode::Once => "ONCE",
                            }
                        )),
                        Step::Query(
                            ":ZERO:AUTO?".into(),
                            Check::ExpectedBoolean(*mode == AutoZeroMode::On),
                        ),
                        Step::Query(":SYST:ERR?".into(), Check::Errors),
                    ])
                }
                DmmReadAutoZero => {
                    return Ok(vec![Step::Query(":ZERO:AUTO?".into(), Check::Boolean)])
                }
                DmmSetDisplayEnabled { enabled } | DmmSetMathEnabled { enabled } => {
                    let root = if matches!(request, DmmSetDisplayEnabled { .. }) {
                        ":DISP"
                    } else {
                        ":CALC:STAT"
                    };
                    return Ok(vec![
                        Step::Write(format!("{root} {}", if *enabled { "ON" } else { "OFF" })),
                        Step::Query(format!("{root}?"), Check::ExpectedBoolean(*enabled)),
                        Step::Query(":SYST:ERR?".into(), Check::Errors),
                    ]);
                }
                DmmReadDisplayEnabled | DmmReadMathEnabled => {
                    return Ok(vec![Step::Query(
                        if matches!(request, DmmReadDisplayEnabled) {
                            ":DISP?"
                        } else {
                            ":CALC:STAT?"
                        }
                        .into(),
                        Check::Boolean,
                    )])
                }
                _ => {}
            }
            if self.continuous {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "continuous arm has no scalar FETCH/READ stream",
                ));
            }
            match request {
                DmmConfigureVoltageDcIntegration { range, nplc } => {
                    if range.is_some_and(|r| !within(r, f64::from_bits(1), 1000.0))
                        || ![0.02, 0.2, 1.0, 10.0, 100.0].contains(nplc)
                    {
                        return Err(error(ErrorKind::InvalidArgument, "invalid DC range/NPLC"));
                    }
                    let mut steps = vec![
                        Step::Write(format!(
                            ":CONF:VOLT:DC {},DEF",
                            range
                                .map(|r| real12(
                                    [0.1, 1.0, 10.0, 100.0, 1000.0]
                                        .into_iter()
                                        .find(|v| *v >= r)
                                        .expect("validated range")
                                ))
                                .unwrap_or_else(|| "DEF".into())
                        )),
                        Step::Write(format!(":VOLT:DC:NPLC {}", real12(*nplc))),
                        Step::Query(":FUNC?".into(), Check::Text("\"VOLT\"")),
                        Step::Query(
                            ":VOLT:DC:RANG:AUTO?".into(),
                            Check::Exact(if range.is_none() { 1.0 } else { 0.0 }),
                        ),
                        Step::Query(":VOLT:DC:NPLC?".into(), Check::Exact(*nplc)),
                    ];
                    if let Some(requested) = range {
                        let nominal = [0.1, 1.0, 10.0, 100.0, 1000.0]
                            .into_iter()
                            .find(|v| v >= requested)
                            .expect("validated range");
                        steps.push(Step::Query(":VOLT:DC:RANG?".into(), Check::Exact(nominal)));
                    }
                    steps.push(Step::Query(":SYST:ERR?".into(), Check::Errors));
                    return Ok(steps);
                }
                DmmConfigureVoltageAcBandwidth {
                    range,
                    minimum_bandwidth_hz,
                } => {
                    if range.is_some_and(|r| !within(r, f64::from_bits(1), 750.0))
                        || ![3.0, 20.0, 200.0].contains(minimum_bandwidth_hz)
                    {
                        return Err(error(
                            ErrorKind::InvalidArgument,
                            "invalid AC range/minimum bandwidth",
                        ));
                    }
                    let mut steps = vec![
                        Step::Write(format!(
                            ":CONF:VOLT:AC {},DEF",
                            range
                                .map(|r| real12(
                                    [0.1, 1.0, 10.0, 100.0, 750.0]
                                        .into_iter()
                                        .find(|v| *v >= r)
                                        .expect("validated range")
                                ))
                                .unwrap_or_else(|| "DEF".into())
                        )),
                        Step::Write(format!(":DET:BAND {}", real12(*minimum_bandwidth_hz))),
                        Step::Query(":FUNC?".into(), Check::Text("\"VOLT:AC\"")),
                        Step::Query(
                            ":VOLT:AC:RANG:AUTO?".into(),
                            Check::Exact(if range.is_none() { 1.0 } else { 0.0 }),
                        ),
                        Step::Query(":DET:BAND?".into(), Check::Exact(*minimum_bandwidth_hz)),
                    ];
                    if let Some(requested) = range {
                        let nominal = [0.1, 1.0, 10.0, 100.0, 750.0]
                            .into_iter()
                            .find(|v| v >= requested)
                            .expect("validated range");
                        steps.push(Step::Query(":VOLT:AC:RANG?".into(), Check::Exact(nominal)));
                    }
                    steps.push(Step::Query(":SYST:ERR?".into(), Check::Errors));
                    return Ok(steps);
                }
                DmmReadNplc => return Ok(vec![Step::Query(":VOLT:DC:NPLC?".into(), Check::Nplc)]),
                DmmReadAcBandwidth => {
                    return Ok(vec![Step::Query(":DET:BAND?".into(), Check::Bandwidth)])
                }
                DmmArmImmediate { .. } | DmmInitiate => {
                    if self.dmm_unit.is_none() {
                        return Err(error(
                            ErrorKind::InvalidArgument,
                            "configure function before arming",
                        ));
                    }
                    if matches!(request, DmmArmImmediate { continuous: true }) {
                        if !self.revision2 {
                            return Err(error(ErrorKind::UnsupportedOperation,"continuous no-store arm requires commissioned measurement revision2+"));
                        }
                        let mut steps = self.dmm_guards()?;
                        steps.extend(vec![
                            Step::Write(":DATA:FEED RDG_STORE,\"\"".into()),
                            Step::Write(":SAMP:COUN 1".into()),
                            Step::Write(":TRIG:SOUR IMM".into()),
                            Step::Write(":TRIG:COUN INF".into()),
                            Step::Query(":DATA:FEED?".into(), Check::Text("\"\"")),
                            Step::Query(":SAMP:COUN?".into(), Check::Exact(1.0)),
                            Step::Query(":TRIG:SOUR?".into(), Check::Text("IMM")),
                            Step::Query(":TRIG:COUN?".into(), Check::Exact(9.9e37)),
                            Step::Query(":SYST:ERR?".into(), Check::Errors),
                            Step::Write(":INIT".into()),
                        ]);
                        return Ok(steps);
                    }
                    let mut steps = self.dmm_guards()?;
                    steps.extend(self.finite_dmm());
                    steps.push(Step::Write(":INIT".into()));
                    return Ok(steps);
                }
                DmmRead | DmmFetch => {
                    let unit = self.dmm_unit.ok_or_else(|| {
                        error(
                            ErrorKind::InvalidArgument,
                            "configure function before reading",
                        )
                    })?;
                    if matches!(request, DmmFetch) {
                        if !self.pending {
                            return Err(error(
                                ErrorKind::InvalidArgument,
                                "no finite initiated acquisition",
                            ));
                        }
                        let mut steps = vec![Step::Query("*OPC?".into(), Check::Exact(1.0))];
                        steps.extend(self.dmm_guards()?);
                        steps.push(Step::MutatingQuery(":FETC?".into(), Check::Dmm(unit)));
                        return Ok(steps);
                    }
                    let mut steps = self.dmm_guards()?;
                    steps.extend(self.finite_dmm());
                    steps.push(Step::MutatingQuery(":READ?".into(), Check::Dmm(unit)));
                    return Ok(steps);
                }
                _ => {}
            }
            let (root, range, max, unit) = match request {
                DmmMeasureVoltageDc { range } => (":MEAS:VOLT:DC?", range, 1000.0, Unit::Volt),
                DmmMeasureVoltageAc { range } => (":MEAS:VOLT:AC?", range, 750.0, Unit::Volt),
                DmmMeasureCurrentDc { range } => (":MEAS:CURR:DC?", range, 3.0, Unit::Ampere),
                DmmMeasureCurrentAc { range } => (":MEAS:CURR:AC?", range, 3.0, Unit::Ampere),
                DmmMeasureResistance { range } | DmmMeasureResistance2Wire { range } => {
                    (":MEAS:RES?", range, 1e8, Unit::Ohm)
                }
                DmmMeasureResistance4Wire { range } => (":MEAS:FRES?", range, 1e8, Unit::Ohm),
                _ => {
                    return Err(error(
                        ErrorKind::UnsupportedOperation,
                        "unsupported DMM method",
                    ))
                }
            };
            if range.is_some_and(|v| !within(v, f64::from_bits(1), max)) {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "range outside documented bound",
                ));
            }
            return Ok(vec![Step::MutatingQuery(
                format!(
                    "{root} {},DEF",
                    range.map(real12).unwrap_or_else(|| "DEF".into())
                ),
                Check::Dmm(unit),
            )]);
        }
        if self.model == Model::Agilent53132A {
            match request {
                CounterSetRelativeTriggerLevel { event, percent } => {
                    if !matches!(event, 1 | 2)
                        || !percent.is_finite()
                        || !(0.0..=100.0).contains(percent)
                        || percent % 10.0 != 0.0
                    {
                        return Err(error(
                            ErrorKind::InvalidArgument,
                            "events1/2 and relative10-percent grid required",
                        ));
                    }
                    return Ok(vec![]);
                }
                CounterConfigureInput { .. } => {
                    input_valid(request)?;
                    return Ok(vec![]);
                }
                CounterSelectChannel { channel } => {
                    if !matches!(channel, 1 | 2) {
                        return Err(error(ErrorKind::InvalidArgument, "only channels1/2"));
                    }
                    return Ok(vec![]);
                }
                CounterSetGateTime { seconds } => {
                    gate_ticks(*seconds)?;
                    return Ok(vec![]);
                }
                CounterSetTimeIntervalStopDelay { seconds } => {
                    seconds.map(interval_ticks).transpose()?;
                    return Ok(vec![]);
                }
                Abort => {
                    return Ok(vec![
                        Step::Query(":INIT:CONT?".into(), Check::Exact(0.0)),
                        Step::Write(":ABOR".into()),
                        Step::Query(":INIT:CONT?".into(), Check::Exact(0.0)),
                        Step::Query(":STAT:OPER:COND?".into(), Check::CounterIdle),
                        Step::Query(":SYST:ERR?".into(), Check::Errors),
                    ])
                }
                CounterMeasureTimeInterval {
                    start_channel,
                    stop_channel,
                } => {
                    if *start_channel != 1 || !matches!(stop_channel, 1 | 2) {
                        return Err(error(
                            ErrorKind::InvalidArgument,
                            "TINT supports physical1→1(common) or1→2(separate)",
                        ));
                    }
                    let common = *stop_channel == 1;
                    // Validate both event thresholds against the actually routed amplifier before mutation.
                    if common {
                        if let Some(CounterConfigureInput { attenuation, .. }) = self.inputs.get(&1)
                        {
                            if let Some(CounterConfigureInput { level_volts, .. }) =
                                self.inputs.get(&2)
                            {
                                if !self.relative.contains_key(&2) {
                                    input_valid(&CounterConfigureInput {
                                        channel: 2,
                                        level_volts: *level_volts,
                                        attenuation: *attenuation,
                                        slope: EdgeSlope::Positive,
                                        coupling: SignalCoupling::Dc,
                                        low_pass_enabled: false,
                                    })?;
                                }
                            }
                        }
                    }
                    let mut steps = vec![
                        Step::Write(":CONF:TINT (@1),(@2)".into()),
                        Step::Write(format!(
                            ":SENS:EVEN2:FEED \"{}\"",
                            if common { "INP1" } else { "INP2" }
                        )),
                        Step::Query(
                            ":SENS:EVEN2:FEED?".into(),
                            Check::Text(if common { "\"INP\"" } else { "\"INP2\"" }),
                        ),
                    ];
                    if common && !self.inputs.contains_key(&1) && !self.relative.contains_key(&2) {
                        if let Some(CounterConfigureInput { level_volts, .. }) = self.inputs.get(&2)
                        {
                            steps.insert(
                                0,
                                Step::Query(":INP1:ATT?".into(), Check::RoutedInput(*level_volts)),
                            );
                        }
                    }
                    for n in [1, 2] {
                        steps.extend(self.input_steps(n, common && n == 2));
                    }
                    // CONF restores default arming. Reapply the independent TINT holdoff afterwards.
                    steps.push(Step::Write(":SENS:TINT:ARM:STAR:SOUR IMM".into()));
                    steps.push(Step::Write(format!(
                        ":SENS:TINT:ARM:STOP:SOUR {}",
                        if self.interval_stop_ticks.is_some() {
                            "TIM"
                        } else {
                            "IMM"
                        }
                    )));
                    if let Some(ticks) = self.interval_stop_ticks {
                        steps.push(Step::Write(format!(
                            ":SENS:TINT:ARM:STOP:TIM {}",
                            gate_text(ticks)
                        )));
                    }
                    steps.push(Step::Query(
                        ":SENS:TINT:ARM:STAR:SOUR?".into(),
                        Check::Text("IMM"),
                    ));
                    steps.push(Step::Query(
                        ":SENS:TINT:ARM:STOP:SOUR?".into(),
                        Check::Text(if self.interval_stop_ticks.is_some() {
                            "TIM"
                        } else {
                            "IMM"
                        }),
                    ));
                    if let Some(ticks) = self.interval_stop_ticks {
                        steps.push(Step::Query(
                            ":SENS:TINT:ARM:STOP:TIM?".into(),
                            Check::Exact(f64::from(ticks) / 100_000.0),
                        ));
                    }
                    steps.extend([
                        Step::Write(":FORM ASC".into()),
                        Step::Query(":FORM?".into(), Check::Text("ASC")),
                        Step::Query(":SYST:ERR?".into(), Check::Errors),
                        Step::MutatingQuery(":READ:TINT?".into(), Check::Interval),
                    ]);
                    return Ok(steps);
                }
                _ => {}
            }
            let (function, unit) = if matches!(request, CounterMeasureFrequency) {
                ("FREQ", Unit::Hertz)
            } else {
                ("PER", Unit::Second)
            };
            let mut steps = vec![Step::Write(format!(
                ":CONF:{function} DEF,DEF,(@{})",
                self.channel
            ))];
            steps.extend(self.input_steps(self.channel, false));
            steps.extend([
                Step::Write(":SENS:FREQ:ARM:STAR:SOUR IMM".into()),
                Step::Write(":SENS:FREQ:ARM:STOP:SOUR TIM".into()),
                Step::Write(format!(
                    ":SENS:FREQ:ARM:STOP:TIM {}",
                    gate_text(self.gate_ticks)
                )),
                Step::Query(":SENS:FREQ:ARM:STAR:SOUR?".into(), Check::Text("IMM")),
                Step::Query(":SENS:FREQ:ARM:STOP:SOUR?".into(), Check::Text("TIM")),
                Step::Query(
                    ":SENS:FREQ:ARM:STOP:TIM?".into(),
                    Check::Exact(f64::from(self.gate_ticks) / 100_000.0),
                ),
                Step::Write(":FORM ASC".into()),
                Step::Query(":FORM?".into(), Check::Text("ASC")),
                Step::Query(":SYST:ERR?".into(), Check::Errors),
                Step::MutatingQuery(format!(":READ:{function}?"), Check::Counter(unit)),
            ]);
            return Ok(steps);
        }
        // Validate structural requests before even the read-only guard prefix.
        let tail = match request {
            FunctionGeneratorSetFrequency { hz } => {
                if !within(*hz, 0.0001, 15e6) {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Frequency outside qualified sine range",
                    ));
                }
                vec![Step::Write(format!(":FREQ {}", real12(*hz)))]
            }
            FunctionGeneratorSetAmplitude { vpp } => {
                if !within(*vpp, 0.05, 10.0) {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Amplitude outside50Ohm Vpp range",
                    ));
                }
                let text = real12(*vpp);
                let rounded = decimal(&text)?;
                vec![
                    Step::Query(
                        ":VOLT:OFFS?".into(),
                        Check::OffsetForAmplitude(*vpp, rounded),
                    ),
                    Step::Write(format!(":VOLT {text}")),
                ]
            }
            FunctionGeneratorSetOffset { volts } => {
                if !within(*volts, -4.0, 4.0) {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Offset outside coupled envelope",
                    ));
                }
                let text = real12(*volts);
                let rounded = decimal(&text)?;
                vec![
                    Step::Query(":VOLT?".into(), Check::AmplitudeForOffset(*volts, rounded)),
                    Step::Write(format!(":VOLT:OFFS {text}")),
                ]
            }
            FunctionGeneratorReadFrequency => vec![Step::Query(":FREQ?".into(), Check::Frequency)],
            _ => unreachable!(),
        };
        let mut steps = guards();
        steps.extend(tail);
        Ok(steps)
    }
    fn decode(&self, check: Check, body: &str) -> Result<Option<CatalogReply>> {
        let device = || {
            error(
                ErrorKind::Device,
                "Device setting/result outside commissioned contract",
            )
        };
        let parse = || error(ErrorKind::Parse, "Unexpected scalar grammar");
        match check {
            Check::RoutedInput(level) => {
                let att = decimal(body)?;
                if ![1.0, 10.0].contains(&att) {
                    return Err(parse());
                }
                input_valid(&CatalogRequest::CounterConfigureInput {
                    channel: 2,
                    level_volts: level,
                    attenuation: att,
                    slope: EdgeSlope::Positive,
                    coupling: SignalCoupling::Dc,
                    low_pass_enabled: false,
                })?;
                Ok(None)
            }
            Check::AdmissionZero => {
                let n = match body {
                    "0" => false,
                    "1" => true,
                    _ => return Err(parse()),
                };
                if n {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "disable autozero/math before exclusive voltage polling",
                    ));
                }
                Ok(None)
            }
            Check::ExpectedBoolean(expected) => {
                let actual = match body {
                    "0" => false,
                    "1" => true,
                    _ => return Err(parse()),
                };
                if actual != expected {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Boolean => match body {
                "0" => Ok(Some(CatalogReply::Boolean(false))),
                "1" => Ok(Some(CatalogReply::Boolean(true))),
                _ => Err(parse()),
            },
            Check::AutoZeroFunction => {
                if matches!(
                    body,
                    "\"VOLT\"" | "\"VOLT:DC\"" | "\"CURR\"" | "\"CURR:DC\"" | "\"RES\""
                ) {
                    Ok(None)
                } else if matches!(
                    body,
                    "\"VOLT:AC\""
                        | "\"CURR:AC\""
                        | "\"FRES\""
                        | "\"FREQ\""
                        | "\"PER\""
                        | "\"CONT\""
                        | "\"DIOD\""
                        | "\"VOLT:DC:RAT\""
                ) {
                    Err(error(
                        ErrorKind::InvalidArgument,
                        "autozero selectable only for DC voltage/current and two-wire resistance",
                    ))
                } else {
                    Err(parse())
                }
            }
            Check::Text(expected) => {
                if body != expected && !(expected == "\"VOLT\"" && body == "\"VOLT:DC\"") {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Exact(expected) => {
                if decimal(body)? != expected {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Nplc | Check::Bandwidth => {
                let value = bounded(body)?;
                let (allowed, unit): (&[f64], Unit) = if matches!(check, Check::Nplc) {
                    (&[0.02, 0.2, 1.0, 10.0, 100.0], Unit::PowerLineCycle)
                } else {
                    (&[3.0, 20.0, 200.0], Unit::Hertz)
                };
                if !allowed.contains(&value) {
                    return Err(device());
                }
                Ok(quantity(value, unit))
            }
            Check::CounterIdle => {
                let value = decimal(body)?;
                if !(0.0..=65535.0).contains(&value) || value.fract() != 0.0 {
                    return Err(parse());
                }
                if value as u16 & 16 != 0 {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Errors => {
                let (code, message) = body.split_once(',').ok_or_else(parse)?;
                if !message.starts_with('"') || !message.ends_with('"') || message.len() < 2 {
                    return Err(parse());
                }
                if decimal(code)? != 0.0 {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Interval => {
                let value = counter_number(body)?;
                if !(-1e-9..=100000.0).contains(&value) || value == 9.91e37 {
                    return Err(device());
                }
                Ok(quantity(value, Unit::Second))
            }
            Check::Dmm(unit) => {
                let b = body.as_bytes();
                if b.len() != 15
                    || !matches!(b[0], b'+' | b'-')
                    || !b[1].is_ascii_digit()
                    || b[2] != b'.'
                    || !b[3..11].iter().all(u8::is_ascii_digit)
                    || b[11] != b'E'
                    || !matches!(b[12], b'+' | b'-')
                    || !b[13..15].iter().all(u8::is_ascii_digit)
                {
                    return Err(parse());
                }
                if body == "+9.90000000E+37" {
                    return Ok(Some(CatalogReply::Quantity(Quantity {
                        value: 0.0,
                        unit,
                        status: MeasurementStatus::Overload,
                    })));
                }
                Ok(quantity(bounded(body)?, unit))
            }
            Check::Counter(unit) => {
                let split = body.find(['E', 'e']).ok_or_else(parse)?;
                let mantissa = &body[..split];
                let exponent = body[split + 1..].trim_start_matches(['+', '-']);
                if exponent.is_empty()
                    || exponent.len() > 3
                    || !exponent.bytes().all(|b| b.is_ascii_digit())
                {
                    return Err(parse());
                }
                let digits: Vec<_> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
                let significant = digits
                    .iter()
                    .position(|b| *b != b'0')
                    .map(|i| digits.len() - i)
                    .unwrap_or(1);
                if significant > 15 {
                    return Err(parse());
                }
                let value = decimal(body)?;
                if value == 9.91e37
                    || if unit == Unit::Hertz {
                        !(0.1..=225e6).contains(&value)
                    } else {
                        !(4.44e-9..=10.0).contains(&value)
                    }
                {
                    return Err(device());
                }
                Ok(quantity(value, unit))
            }
            Check::Shape => {
                if body == "SIN" {
                    Ok(None)
                } else if ["SQU", "TRI", "RAMP", "NOIS", "DC", "USER"].contains(&body) {
                    Err(device())
                } else {
                    Err(parse())
                }
            }
            Check::Vpp => {
                if body == "VPP" {
                    Ok(None)
                } else if ["VRMS", "DBM"].contains(&body) {
                    Err(device())
                } else {
                    Err(parse())
                }
            }
            Check::Disabled => match body {
                "0" => Ok(None),
                "1" => Err(device()),
                _ => Err(parse()),
            },
            Check::Load => {
                let value = decimal(body)?;
                if value == 9.9e37 {
                    return Err(device());
                }
                if value.abs() >= 1e30 {
                    return Err(parse());
                }
                if value <= 0.0 {
                    return Err(parse());
                }
                if value != 50.0 {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Frequency => {
                let value = bounded(body)?;
                if !within(value, 0.0001, 15e6) {
                    return Err(device());
                }
                Ok(quantity(value, Unit::Hertz))
            }
            Check::OffsetForAmplitude(original, rounded) => {
                let offset = bounded(body)?;
                if !within(offset, -4.0, 4.0) {
                    return Err(device());
                }
                if !pair(original, offset) || !pair(rounded, offset) {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Requested amplitude conflicts with current offset",
                    ));
                }
                Ok(None)
            }
            Check::AmplitudeForOffset(original, rounded) => {
                let amplitude = bounded(body)?;
                if !within(amplitude, 0.05, 10.0) {
                    return Err(device());
                }
                if !pair(amplitude, original) || !pair(amplitude, rounded) {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Requested offset conflicts with current amplitude",
                    ));
                }
                Ok(None)
            }
        }
    }
    fn invalidate(&mut self) {
        self.dmm_unit = None;
        self.dmm_configuration = None;
        self.pending = false;
        self.continuous = false;
        self.fast_poll = false;
        self.relative.clear();
        self.inputs.clear();
        self.channel = 1;
        self.gate_ticks = 10_000;
        self.interval_stop_ticks = None;
    }
    fn requirements(&self, op: CatalogOperation) -> instrument_scpi::MessageCapabilities {
        instrument_scpi::MessageCapabilities {
            max_body_bytes: if op == CatalogOperation::DeviceClear
                || self.model == Model::Agilent34401A && op == CatalogOperation::Abort
            {
                0
            } else {
                256
            },
            exclusive_session: self.model == Model::Agilent53132A
                || self.model == Model::Agilent34401A
                    && matches!(
                        op,
                        CatalogOperation::DmmConfigureVoltageDcIntegration
                            | CatalogOperation::DmmConfigureVoltageAcBandwidth
                            | CatalogOperation::DmmRead
                            | CatalogOperation::DmmFetch
                            | CatalogOperation::DmmInitiate
                            | CatalogOperation::DmmArmImmediate
                            | CatalogOperation::DmmBeginVoltageDcPolling
                            | CatalogOperation::DmmPollVoltageDc
                            | CatalogOperation::DmmEndVoltageDcPolling
                            | CatalogOperation::DmmSetAutoZero
                            | CatalogOperation::DmmSetDisplayEnabled
                            | CatalogOperation::DmmSetMathEnabled
                    ),
            addressed_clear: matches!(
                op,
                CatalogOperation::DeviceClear | CatalogOperation::AbortAndReset
            ) || self.model == Model::Agilent34401A
                && matches!(
                    op,
                    CatalogOperation::Abort | CatalogOperation::DmmArmImmediate
                ),
            ..Default::default()
        }
    }
    fn is_recovery(&self, request: &CatalogRequest) -> bool {
        matches!(
            request,
            CatalogRequest::DeviceClear | CatalogRequest::AbortAndReset
        )
    }
    fn commit(&mut self, request: &CatalogRequest) {
        use CatalogRequest::*;
        if matches!(request, Reset | DeviceClear | AbortAndReset)
            || self.model == Model::Agilent34401A && matches!(request, Abort)
        {
            self.dmm_unit = None;
            self.dmm_configuration = None;
            self.pending = false;
            self.continuous = false;
            self.fast_poll = false;
            self.relative.clear();
            if matches!(request, Reset | AbortAndReset) {
                self.channel = 1;
                self.gate_ticks = 10_000;
                self.interval_stop_ticks = None;
                self.inputs.clear();
            }
            return;
        }
        if self.model == Model::Agilent34401A {
            match request {
                DmmBeginVoltageDcPolling { .. } => self.fast_poll = true,
                DmmEndVoltageDcPolling => self.fast_poll = false,
                DmmConfigureVoltageDcIntegration { .. } | DmmConfigureVoltageAcBandwidth { .. } => {
                    self.dmm_unit = Some(Unit::Volt);
                    self.dmm_configuration = Some(request.clone());
                }
                DmmArmImmediate { continuous } => {
                    self.pending = true;
                    self.continuous = *continuous;
                }
                DmmInitiate => self.pending = true,
                DmmRead | DmmFetch => self.pending = false,
                DmmMeasureVoltageDc { .. }
                | DmmMeasureVoltageAc { .. }
                | DmmMeasureCurrentDc { .. }
                | DmmMeasureCurrentAc { .. }
                | DmmMeasureResistance { .. }
                | DmmMeasureResistance2Wire { .. }
                | DmmMeasureResistance4Wire { .. } => {
                    self.dmm_unit = None;
                    self.dmm_configuration = None;
                }
                _ => {}
            };
        }
        if self.model == Model::Agilent53132A {
            match request {
                CounterSelectChannel { channel } => self.channel = *channel,
                CounterSetGateTime { seconds } => {
                    self.gate_ticks = gate_ticks(*seconds).expect("validated gate")
                }
                CounterSetTimeIntervalStopDelay { seconds } => {
                    self.interval_stop_ticks =
                        seconds.map(|v| interval_ticks(v).expect("validated interval holdoff"))
                }
                CounterConfigureInput { channel, .. } => {
                    self.inputs.insert(*channel, request.clone());
                    self.relative.remove(channel);
                }
                CounterSetRelativeTriggerLevel { event, percent } => {
                    self.relative.insert(*event, *percent);
                }
                _ => {}
            }
        }
    }
}
fn input_valid(request: &CatalogRequest) -> Result<()> {
    if let CatalogRequest::CounterConfigureInput {
        channel,
        level_volts,
        attenuation,
        ..
    } = request
    {
        let ticks = 200.0 / attenuation;
        let max = 5.125 * attenuation;
        if !matches!(channel, 1 | 2)
            || !matches!(*attenuation, 1.0 | 10.0)
            || !within(*level_volts, -max, max)
            || *level_volts != (level_volts * ticks).round() / ticks
        {
            return Err(error(
                ErrorKind::InvalidArgument,
                "trigger center outside attenuator range/grid",
            ));
        }
    }
    Ok(())
}
fn conditioning(request: &CatalogRequest) -> Vec<Step<Check>> {
    if let CatalogRequest::CounterConfigureInput {
        channel,
        level_volts,
        slope,
        coupling,
        low_pass_enabled,
        attenuation,
    } = request
    {
        vec![
            Step::Write(format!(":INP{channel}:ATT {attenuation}")),
            Step::Write(format!(
                ":INP{channel}:COUP {}",
                if *coupling == SignalCoupling::Ac {
                    "AC"
                } else {
                    "DC"
                }
            )),
            Step::Write(format!(
                ":INP{channel}:FILT:STAT {}",
                if *low_pass_enabled { "ON" } else { "OFF" }
            )),
            Step::Write(format!(
                ":SENS:EVEN{channel}:SLOP {}",
                if *slope == EdgeSlope::Positive {
                    "POS"
                } else {
                    "NEG"
                }
            )),
            Step::Write(format!(
                ":SENS:EVEN{channel}:LEV:ABS {}V",
                real12(*level_volts)
            )),
            Step::Query(format!(":INP{channel}:ATT?"), Check::Exact(*attenuation)),
            Step::Query(
                format!(":INP{channel}:COUP?"),
                Check::Text(if *coupling == SignalCoupling::Ac {
                    "AC"
                } else {
                    "DC"
                }),
            ),
            Step::Query(
                format!(":INP{channel}:FILT:STAT?"),
                Check::Exact(if *low_pass_enabled { 1.0 } else { 0.0 }),
            ),
            Step::Query(
                format!(":SENS:EVEN{channel}:SLOP?"),
                Check::Text(if *slope == EdgeSlope::Positive {
                    "POS"
                } else {
                    "NEG"
                }),
            ),
            Step::Query(
                format!(":SENS:EVEN{channel}:LEV:ABS:AUTO?"),
                Check::Exact(0.0),
            ),
            Step::Query(
                format!(":SENS:EVEN{channel}:LEV:ABS?"),
                Check::Exact(*level_volts),
            ),
            Step::Query(
                format!(":INP{channel}:FILT:LPAS:FREQ?"),
                Check::Exact(100000.0),
            ),
            Step::Query(":SYST:ERR?".into(), Check::Errors),
        ]
    } else {
        vec![]
    }
}
impl Core {
    fn input_steps(&self, n: u32, common_stop: bool) -> Vec<Step<Check>> {
        let relative = self.relative.get(&n).copied();
        let mut steps = self.inputs.get(&n).map(conditioning).unwrap_or_default();
        steps.retain(|s| {
            let msg = match s {
                Step::Write(m) | Step::Query(m, _) => m,
                _ => return true,
            };
            !(common_stop && msg.starts_with(":INP2"))
                && !(relative.is_some() && msg.contains(":LEV:ABS"))
        });
        if let Some(percent) = relative {
            steps.extend([
                Step::Write(format!(":SENS:EVEN{n}:LEV:ABS:AUTO OFF")),
                Step::Write(format!(":SENS:EVEN{n}:LEV:REL {percent}PCT")),
                Step::Write(format!(":SENS:EVEN{n}:LEV:ABS:AUTO ON")),
                Step::Query(format!(":SENS:EVEN{n}:LEV:REL?"), Check::Exact(percent)),
                Step::Query(format!(":SENS:EVEN{n}:LEV:ABS:AUTO?"), Check::Exact(1.0)),
            ]);
        }
        steps
    }
    fn reset_guards(&self) -> Vec<Step<Check>> {
        if self.model == Model::Agilent34401A {
            vec![
                Step::Query(":FUNC?".into(), Check::Text("\"VOLT\"")),
                Step::Query(":TRIG:SOUR?".into(), Check::Text("IMM")),
                Step::Query(":TRIG:COUN?".into(), Check::Exact(1.0)),
            ]
        } else {
            vec![
                Step::Query(":INIT:CONT?".into(), Check::Exact(0.0)),
                Step::Query(":FORM?".into(), Check::Text("ASC")),
                Step::Query(":STAT:OPER:COND?".into(), Check::CounterIdle),
            ]
        }
    }
    fn dmm_guards(&self) -> Result<Vec<Step<Check>>> {
        let config = self.dmm_configuration.as_ref().ok_or_else(|| {
            error(
                ErrorKind::InvalidArgument,
                "Configure DMM before split-phase operation",
            )
        })?;
        let (root, range, value, setting, function) = match config {
            CatalogRequest::DmmConfigureVoltageDcIntegration { range, nplc } => {
                (":VOLT:DC", range, *nplc, ":VOLT:DC:NPLC?", "\"VOLT\"")
            }
            CatalogRequest::DmmConfigureVoltageAcBandwidth {
                range,
                minimum_bandwidth_hz,
            } => (
                ":VOLT:AC",
                range,
                *minimum_bandwidth_hz,
                ":DET:BAND?",
                "\"VOLT:AC\"",
            ),
            _ => unreachable!(),
        };
        let mut steps = vec![
            Step::Query(":FUNC?".into(), Check::Text(function)),
            Step::Query(
                format!("{root}:RANG:AUTO?"),
                Check::Exact(if range.is_none() { 1.0 } else { 0.0 }),
            ),
            Step::Query(setting.into(), Check::Exact(value)),
        ];
        if let Some(range) = range {
            let buckets = if root == ":VOLT:DC" {
                [0.1, 1.0, 10.0, 100.0, 1000.0]
            } else {
                [0.1, 1.0, 10.0, 100.0, 750.0]
            };
            let realized = buckets.into_iter().find(|v| v >= range).expect("validated");
            steps.push(Step::Query(format!("{root}:RANG?"), Check::Exact(realized)));
        }
        steps.push(Step::Query(":CALC:STAT?".into(), Check::AdmissionZero));
        Ok(steps)
    }
    fn finite_dmm(&self) -> Vec<Step<Check>> {
        let mut steps = vec![];
        if self.revision2 {
            steps.push(Step::Write(":DATA:FEED RDG_STORE,\"CALC\"".into()));
        }
        steps.extend([
            Step::Write(":SAMP:COUN 1".into()),
            Step::Write(":TRIG:SOUR IMM".into()),
            Step::Write(":TRIG:COUN 1".into()),
            Step::Query(":SAMP:COUN?".into(), Check::Exact(1.0)),
            Step::Query(":TRIG:SOUR?".into(), Check::Text("IMM")),
            Step::Query(":TRIG:COUN?".into(), Check::Exact(1.0)),
            Step::Query(":SYST:ERR?".into(), Check::Errors),
        ]);
        steps
    }
}
fn counter_number(body: &str) -> Result<f64> {
    let (mantissa, exponent) = body
        .split_once(['E', 'e'])
        .ok_or_else(|| error(ErrorKind::Parse, "counter exponent missing"))?;
    let exponent = exponent.trim_start_matches(['+', '-']);
    let digits = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .collect::<Vec<_>>();
    if exponent.is_empty()
        || exponent.len() > 3
        || !exponent.bytes().all(|b| b.is_ascii_digit())
        || digits
            .iter()
            .position(|b| *b != b'0')
            .map(|i| digits.len() - i)
            .unwrap_or(1)
            > 15
    {
        return Err(error(ErrorKind::Parse, "invalid counter grammar/precision"));
    }
    decimal(body)
}
