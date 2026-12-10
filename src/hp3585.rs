//! Native 3585B scalar subset; SP selects stored data, T6 refreshes only its selected point.
use crate::message_backend::{self as tx, error, Engine, Step};
use instrument_api::{catalog::*, *};
use instrument_scpi::Connector;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commissioning {
    Unknown,
    QualifiedNativeScalarConfirmed,
    /// Normal-mode serial applicability >=3008A00860 commissioned against the manual.
    QualifiedNativeTraceNormalModeConfirmed,
}
#[derive(Clone, Debug)]
pub struct Binding {
    pub endpoint: Endpoint,
    pub commissioning: Commissioning,
    pub sweep_timeout: Option<std::time::Duration>,
    pub ungated_zero_span_confirmed: bool,
}
#[derive(Clone)]
pub struct Factory {
    routes: BTreeMap<(String, String), (bool, Option<std::time::Duration>, bool)>,
    connector: Arc<dyn Connector>,
    sweep_timeout: std::time::Duration,
    #[cfg(feature = "async")]
    native: Option<Arc<dyn instrument_scpi::AsyncConnector>>,
}
fn scalar_operations() -> BTreeSet<Operation> {
    use CatalogOperation::*;
    [
        SpectrumAnalyzerSetCenterFrequency,
        SpectrumAnalyzerSetSpan,
        SpectrumAnalyzerSetRbw,
        SpectrumAnalyzerSetVbw,
        SpectrumAnalyzerSetRefLevel,
        SpectrumAnalyzerMarkerPeak,
        SpectrumAnalyzerMarkerX,
        SpectrumAnalyzerMarkerY,
    ]
    .into_iter()
    .map(Operation::Catalog)
    .collect()
}
fn endpoint(endpoint: &Endpoint) -> Result<()> {
    if !endpoint.scheme.is_ascii() {
        return Err(error(
            ErrorKind::InvalidArgument,
            "ASCII hpib scheme required",
        ));
    }
    tx::validate_endpoint(endpoint)
}
impl Factory {
    pub fn new(bindings: Vec<Binding>, connector: Arc<dyn Connector>) -> Result<Self> {
        if bindings.is_empty() || bindings.len() > 4096 {
            return Err(error(
                ErrorKind::InvalidArgument,
                "Bind1..4096 qualified native endpoints",
            ));
        }
        let mut routes = BTreeMap::new();
        for binding in bindings {
            endpoint(&binding.endpoint)?;
            if binding.sweep_timeout.is_some_and(|d| {
                d.is_zero()
                    || d > std::time::Duration::from_secs(600)
                    || d.as_nanos() % 1_000_000 != 0
            }) {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "per-endpoint sweep budget must be exact1..600000ms",
                ));
            }
            if binding.ungated_zero_span_confirmed
                && binding.commissioning != Commissioning::QualifiedNativeTraceNormalModeConfirmed
            {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "ungated time axis requires normal trace qualification",
                ));
            }
            if !matches!(
                binding.commissioning,
                Commissioning::QualifiedNativeScalarConfirmed
                    | Commissioning::QualifiedNativeTraceNormalModeConfirmed
            ) || routes
                .insert(
                    tx::endpoint_key(&binding.endpoint),
                    (
                        binding.commissioning
                            == Commissioning::QualifiedNativeTraceNormalModeConfirmed,
                        binding.sweep_timeout,
                        binding.ungated_zero_span_confirmed,
                    ),
                )
                .is_some()
            {
                return Err(error(
                    ErrorKind::InvalidArgument,
                    "Explicit qualification and unique endpoints required",
                ));
            }
        }
        Ok(Self {
            routes,
            connector,
            sweep_timeout: std::time::Duration::from_secs(60),
            #[cfg(feature = "async")]
            native: None,
        })
    }
    pub fn with_sweep_timeout(mut self, timeout: std::time::Duration) -> Result<Self> {
        if timeout.is_zero()
            || timeout > std::time::Duration::from_secs(600)
            || timeout != std::time::Duration::from_millis(timeout.as_millis() as u64)
        {
            return Err(error(
                ErrorKind::InvalidArgument,
                "Sweep deadline outside0..600s",
            ));
        }
        self.sweep_timeout = timeout;
        Ok(self)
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
            .contains_key(&tx::endpoint_key(&context.candidate.endpoint))
        {
            return Err(error(
                ErrorKind::InvalidArgument,
                "Unbound qualified endpoint",
            ));
        }
        if !context.required.is_subset(&operations()) {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "Required operation outside native scalar subset",
            ));
        }
        let (extended, budget, ungated) =
            self.routes[&tx::endpoint_key(&context.candidate.endpoint)];
        if !context.required.is_subset(&core_operations(extended)) {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "Trace commissioning required",
            ));
        }
        let core = Core {
            extended,
            sweep_timeout: budget.unwrap_or(self.sweep_timeout),
            ungated,
            state: std::sync::Mutex::new(trace::State::default()),
        };
        if !context.required.is_subset(&core.operations()) {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "ungated time-axis qualification required before opening transport",
            ));
        }
        Ok(core)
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
        DriverDescriptor {
            id: "keysight.hp3585b".into(),
            contract_major: CONTRACT_MAJOR,
            rules: ["HP", "HEWLETT-PACKARD", "Agilent Technologies"]
                .into_iter()
                .map(|m| MatchRule::ExactIdentity {
                    scheme: "hpib".into(),
                    manufacturer: m.into(),
                    model: "3585B".into(),
                })
                .collect(),
            operations: {
                let mut ops =
                    core_operations(self.routes.values().any(|(extended, _, _)| *extended));
                if !self.routes.values().any(|(_, _, ungated)| *ungated) {
                    ops.remove(&Operation::Catalog(
                        CatalogOperation::SpectrumAnalyzerCaptureTimeTrace,
                    ));
                    ops.remove(&Operation::Catalog(
                        CatalogOperation::SpectrumAnalyzerFetchCompletedTimeTrace,
                    ));
                }
                ops
            },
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
#[path = "hp3585_trace.rs"]
mod trace;
struct Core {
    extended: bool,
    sweep_timeout: std::time::Duration,
    state: std::sync::Mutex<trace::State>,
    ungated: bool,
}
fn core_operations(extended: bool) -> BTreeSet<Operation> {
    let mut ops = scalar_operations();
    if extended {
        ops.extend(trace::operations());
    }
    ops
}
fn operations() -> BTreeSet<Operation> {
    core_operations(true)
}
fn integer_hz(value: f64) -> Result<u32> {
    if value.is_finite() && (1.0..=40_100_000.0).contains(&value) && value.fract() == 0.0 {
        Ok(value as u32)
    } else {
        Err(error(
            ErrorKind::InvalidArgument,
            "Require integer1..40100000Hz",
        ))
    }
}
fn tenths(value: f64) -> Result<i32> {
    if value.is_finite() && (-70.0..=40.0).contains(&value) {
        let n = (value * 10.0).round() as i32;
        if value == f64::from(n) / 10.0 {
            return Ok(n);
        }
    }
    Err(error(
        ErrorKind::InvalidArgument,
        "Reference requires integer tenths in -70..40dBm",
    ))
}
fn field(text: &str, integers: usize, fractions: usize) -> Result<f64> {
    let parse = || error(ErrorKind::Parse, "Invalid native fixed field");
    let b = text.as_bytes();
    let point = 1 + integers;
    if b.len() != point + 1 + fractions
        || !matches!(b[0], b'+' | b'-')
        || b[point] != b'.'
        || !b[point + 1..].iter().all(u8::is_ascii_digit)
    {
        return Err(parse());
    }
    let digits = text[1..point].trim_start_matches(' ');
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return Err(parse());
    }
    format!("{}{}.{}", &text[..1], digits, &text[point + 1..])
        .parse::<f64>()
        .map_err(|_| parse())
}
impl Engine for Core {
    type Check = trace::Check;
    fn operations(&self) -> BTreeSet<Operation> {
        let mut ops = core_operations(self.extended);
        if !self.ungated {
            ops.remove(&Operation::Catalog(
                CatalogOperation::SpectrumAnalyzerCaptureTimeTrace,
            ));
            ops.remove(&Operation::Catalog(
                CatalogOperation::SpectrumAnalyzerFetchCompletedTimeTrace,
            ));
        }
        ops
    }
    fn operation_budget(&self, r: &CatalogRequest) -> Result<Option<std::time::Duration>> {
        use CatalogRequest::*;
        if !self.extended
            || !matches!(
                r,
                SpectrumAnalyzerWaitOpc
                    | SpectrumAnalyzerWaitOpcWithTimeout { .. }
                    | SpectrumAnalyzerReadSweepComplete { .. }
                    | SpectrumAnalyzerCaptureTimeTrace { .. }
                    | SpectrumAnalyzerFetchCompletedTimeTrace
                    | SpectrumAnalyzerFetchTrace
                    | SpectrumAnalyzerFetchSpectrum
                    | SpectrumAnalyzerSingleSweep
                    | SpectrumAnalyzerManualPoint { .. }
                    | SpectrumAnalyzerSetTrackingOffset { .. }
                    | SpectrumAnalyzerSetTrackingOffsetEnabled { .. }
            )
        {
            return Ok(None);
        }
        self.trace_budget(r).map(Some)
    }
    fn initial_reply(&self, r: &CatalogRequest) -> CatalogReply {
        if matches!(r, CatalogRequest::SpectrumAnalyzerReadSweepComplete { .. }) {
            CatalogReply::Boolean(self.state.lock().unwrap().complete)
        } else {
            CatalogReply::Unit
        }
    }
    fn should_run(&self, c: &trace::Check) -> Result<bool> {
        match c {
            trace::Check::IfReady => Ok(self.state.lock().unwrap().ready),
            _ => Err(error(
                ErrorKind::DriverContractViolation,
                "invalid condition",
            )),
        }
    }
    fn first_mutation(&mut self, r: &CatalogRequest) {
        self.retire_on_mutation(r);
    }
    fn requirements(&self, op: CatalogOperation) -> instrument_scpi::MessageCapabilities {
        if self.extended {
            trace::requirements(op)
        } else {
            Default::default()
        }
    }
    fn invalidate(&mut self) {
        *self.state.lock().unwrap() = trace::State::default();
    }
    fn commit(&mut self, r: &CatalogRequest) {
        self.trace_commit(r);
    }
    fn decode_bytes(&self, c: trace::Check, b: &[u8]) -> Result<Option<CatalogReply>> {
        self.trace_decode(c, b)
    }
    fn prepare(&self, request: &CatalogRequest) -> Result<Vec<Step<trace::Check>>> {
        use CatalogRequest::*;
        if let Some(plan) = self.trace_prepare(request) {
            return plan;
        }
        let command = match request {
            SpectrumAnalyzerSetCenterFrequency { hz } => format!("CF{}HZ", integer_hz(*hz)?),
            SpectrumAnalyzerSetSpan { hz } => format!("FS{}HZ", integer_hz(*hz)?),
            SpectrumAnalyzerSetRbw { hz } | SpectrumAnalyzerSetVbw { hz } => {
                let value = integer_hz(*hz)?;
                let vb = matches!(request, SpectrumAnalyzerSetVbw { .. });
                if ![3, 10, 30, 100, 300, 1000, 3000, 10000, 30000].contains(&value)
                    && !(vb && value == 1)
                {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Unsupported discrete bandwidth",
                    ));
                }
                format!("{}{}HZ", if vb { "VB" } else { "RB" }, value)
            }
            SpectrumAnalyzerSetRefLevel { dbm } => {
                let n = tenths(*dbm)?;
                format!(
                    "RL{}{}.{}DM",
                    if n < 0 { "-" } else { "" },
                    n.abs() / 10,
                    n.abs() % 10
                )
            }
            SpectrumAnalyzerMarkerPeak => {
                return Ok(vec![Step::Write("CL".into()), Step::Write("SP".into())])
            }
            SpectrumAnalyzerMarkerX | SpectrumAnalyzerMarkerY => {
                return Ok(vec![
                    Step::Write("CL".into()),
                    Step::Query(
                        "D2,T6".into(),
                        if matches!(request, SpectrumAnalyzerMarkerX) {
                            trace::Check::Scalar(Unit::Hertz)
                        } else {
                            trace::Check::Scalar(Unit::Dbm)
                        },
                    ),
                ])
            }
            _ => {
                return Err(error(
                    ErrorKind::UnsupportedOperation,
                    "Operation outside native scalar subset",
                ))
            }
        };
        Ok(if self.extended {
            vec![trace::serial(), Step::Write(command), trace::serial()]
        } else {
            vec![Step::Write(command)]
        })
    }
    fn decode(&self, check: trace::Check, body: &str) -> Result<Option<CatalogReply>> {
        let unit = match check {
            trace::Check::Scalar(unit) => unit,
            trace::Check::MarkerY => self.marker_unit()?,
            _ => {
                return Err(error(
                    ErrorKind::DriverContractViolation,
                    "Raw trace decoder required",
                ))
            }
        };
        let b = body.as_bytes();
        let parse = || {
            error(
                ErrorKind::Parse,
                "Expected24-character native D2 frequency/amplitude record",
            )
        };
        if b.len() != 24 || !b.is_ascii() || b[12] != b',' || &body[21..] != "E-0" {
            return Err(parse());
        }
        let frequency = field(&body[..12], 9, 1)?;
        let amplitude = field(&body[13..21], 4, 2)?;
        if !(0.0..=40_100_000.0).contains(&frequency) {
            return Err(parse());
        }
        Ok(Some(CatalogReply::Quantity(Quantity {
            value: if unit == Unit::Hertz {
                frequency
            } else {
                amplitude
            },
            unit,
            status: MeasurementStatus::Valid,
        })))
    }
}
