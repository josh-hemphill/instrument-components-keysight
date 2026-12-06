//! Native HP 5334A/B counters. See spec/legacy/HP5334A.md and HP5334B.md.
//! The application commissions exclusive REMOTE/native/internal-gating operation.
use crate::message_backend::{self as tx, Engine, Step};
use instrument_api::{catalog::*, *};
use instrument_scpi::Connector;
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Hp5334A,
    Hp5334B,
}
impl Model {
    pub fn name(self) -> &'static str {
        match self {
            Self::Hp5334A => "5334A",
            Self::Hp5334B => "5334B",
        }
    }
    pub fn driver_id(self) -> &'static str {
        match self {
            Self::Hp5334A => "keysight.hp5334a",
            Self::Hp5334B => "keysight.hp5334b",
        }
    }
}
/// Commissioning evidence supplied by the application, never inferred by probing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commissioning {
    Unknown,
    Ciil,
    NativeInternalGatingConfirmed,
}

fn error(kind: ErrorKind, message: &str) -> DriverError {
    DriverError::new(kind, message)
}
fn operations() -> BTreeSet<Operation> {
    [
        CatalogOperation::CounterSelectChannel,
        CatalogOperation::CounterMeasureFrequency,
        CatalogOperation::CounterMeasurePeriod,
        CatalogOperation::CounterSetGateTime,
        CatalogOperation::CounterMeasureTimeInterval,
        CatalogOperation::CounterConfigureInput,
        CatalogOperation::Reset,
    ]
    .into_iter()
    .map(Operation::Catalog)
    .chain([Operation::Reset])
    .collect()
}
fn descriptor(model: Model) -> DriverDescriptor {
    DriverDescriptor {
        id: model.driver_id().into(),
        contract_major: CONTRACT_MAJOR,
        rules: ["HP", "Hewlett-Packard"]
            .into_iter()
            .map(|manufacturer| MatchRule::ExactIdentity {
                scheme: "hpib".into(),
                manufacturer: manufacturer.into(),
                model: model.name().into(),
            })
            .collect(),
        operations: operations(),
    }
}
fn validate(model: Model, context: &OpenContext<'_>) -> Result<()> {
    if !context
        .candidate
        .endpoint
        .scheme
        .trim()
        .eq_ignore_ascii_case("hpib")
        || context.candidate.endpoint.address.trim().is_empty()
    {
        return Err(error(
            ErrorKind::InvalidArgument,
            "HP counter requires a nonempty hpib endpoint",
        ));
    }
    if !context.required.is_subset(&descriptor(model).operations) {
        return Err(error(
            ErrorKind::UnsupportedOperation,
            "required operation unavailable for HP counter",
        ));
    }
    Ok(())
}

/// Statically register this factory in the neutral runtime. Open sends no commands.
#[derive(Clone)]
pub struct Factory {
    model: Model,
    connector: Arc<dyn Connector>,
    #[cfg(feature = "async")]
    native: Option<Arc<dyn instrument_scpi::AsyncConnector>>,
}
impl Factory {
    pub fn new(
        model: Model,
        commissioning: Commissioning,
        connector: Arc<dyn Connector>,
    ) -> Result<Self> {
        if commissioning != Commissioning::NativeInternalGatingConfirmed {
            return Err(error(ErrorKind::InvalidArgument, "confirm native language, internal gating and exclusive REMOTE commissioning before registration"));
        }
        Ok(Self {
            model,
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
}
impl instrument_scpi::ScpiFactoryInspection for Factory {
    fn inspect_operations(
        &self,
        context: &OpenContext<'_>,
        declared: instrument_scpi::MessageCapabilities,
    ) -> Result<BTreeSet<Operation>> {
        validate(self.model, context)?;
        instrument_scpi::procedural::inspect_operations(
            &Core::new(self.model),
            declared,
            context.required,
        )
    }
}
impl DriverFactory for Factory {
    fn descriptor(&self) -> DriverDescriptor {
        descriptor(self.model)
    }
    fn execution_modes(&self) -> BTreeSet<ExecutionMode> {
        let modes = [ExecutionMode::Sync];
        #[cfg(feature = "async")]
        {
            let mut modes: BTreeSet<_> = modes
                .into_iter()
                .chain([ExecutionMode::WorkerAsync])
                .collect();
            if self.native.is_some() {
                modes.insert(ExecutionMode::NativeAsync);
            }
            modes
        }
        #[cfg(not(feature = "async"))]
        {
            modes.into_iter().collect()
        }
    }
    fn open(&self, context: &OpenContext<'_>) -> Result<Box<dyn DeviceBackend>> {
        validate(self.model, context)?;
        Ok(Box::new(tx::Device::new(
            Core::new(self.model),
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
            validate(self.model, context)?;
            let connector = self.native.as_ref().ok_or_else(|| {
                error(
                    ErrorKind::UnsupportedExecutionMode,
                    "native connector not configured",
                )
            })?;
            let io = connector.open(context).await?;
            Ok(Box::new(tx::AsyncDevice::new(
                Core::new(self.model),
                io,
                context.ownership,
            )) as Box<dyn AsyncDeviceBackend>)
        })
    }
}

struct Core {
    model: Model,
    channel: u32,
    gate: Option<f64>,
    inputs: std::collections::BTreeMap<u32, CatalogRequest>,
    common: bool,
}
enum Check {
    Value(Unit, bool),
    Levels(f64, f64),
    Status,
}
fn bad() -> DriverError {
    error(ErrorKind::InvalidArgument,"HP5334 requires both manual trigger intents, own-model conditioning and qualified level grid")
}
impl Core {
    fn new(model: Model) -> Self {
        Self {
            model,
            channel: 1,
            gate: None,
            inputs: Default::default(),
            common: false,
        }
    }
    fn input(&self, r: &CatalogRequest) -> Result<()> {
        if let CatalogRequest::CounterConfigureInput {
            channel,
            level_volts,
            attenuation,
            low_pass_enabled,
            ..
        } = r
        {
            if !matches!(channel, 1 | 2)
                || !matches!(*attenuation, 1.0 | 10.0)
                || *low_pass_enabled && (*channel != 1)
                || !level_volts.is_finite()
                || (*attenuation == 10.0 && *level_volts != 0.0)
                || level_volts.abs() > 5.1
                || *level_volts != (*level_volts * 50.0).round() / 50.0
            {
                return Err(bad());
            }
        }
        Ok(())
    }
}
impl Engine for Core {
    type Check = Check;
    fn can_recover(&self) -> bool {
        false
    }
    fn operations(&self) -> BTreeSet<Operation> {
        operations()
    }
    fn requirements(&self, op: CatalogOperation) -> instrument_scpi::MessageCapabilities {
        instrument_scpi::MessageCapabilities {
            max_body_bytes: 256,
            exclusive_session: true,
            status_byte: op == CatalogOperation::CounterConfigureInput
                || !self.inputs.is_empty()
                    && matches!(
                        op,
                        CatalogOperation::CounterMeasureTimeInterval
                            | CatalogOperation::CounterMeasureFrequency
                            | CatalogOperation::CounterMeasurePeriod
                    ),
            ..Default::default()
        }
    }
    fn prepare(&self, r: &CatalogRequest) -> Result<Vec<Step<Check>>> {
        use CatalogRequest::*;
        match r {
            CounterSelectChannel { channel } => {
                if !matches!(channel, 1 | 2) {
                    return Err(bad());
                }
                return Ok(vec![]);
            }
            CounterConfigureInput { .. } => {
                self.input(r)?;
                return Ok(vec![]);
            }
            CounterSetGateTime { seconds } => {
                if !(0.001..=99.999).contains(seconds) {
                    return Err(bad());
                }
                return Ok(vec![Step::Write(format!(
                    "GA{}",
                    crate::qualified_scpi::real12(*seconds)
                ))]);
            }
            Reset => return Ok(vec![Step::Write("IN".into())]),
            _ => {}
        }
        let (function, unit, common, ti) = match r {
            CounterMeasureFrequency => (self.channel, Unit::Hertz, false, false),
            CounterMeasurePeriod => {
                if self.channel != 1 {
                    return Err(error(
                        ErrorKind::UnsupportedOperation,
                        "period supports A only",
                    ));
                }
                (4, Unit::Second, false, false)
            }
            CounterMeasureTimeInterval {
                start_channel,
                stop_channel,
            } => {
                if *start_channel != 1 || !matches!(stop_channel, 1 | 2) {
                    return Err(bad());
                }
                (5, Unit::Second, *stop_channel == 1, true)
            }
            _ => {
                return Err(error(
                    ErrorKind::UnsupportedOperation,
                    "outside HP5334 qualified operations",
                ))
            }
        };
        if !self.inputs.is_empty() && self.inputs.len() != 2 {
            return Err(bad());
        }
        let mut steps = vec![];
        if !self.inputs.is_empty() {
            steps.push(Step::Write(format!("FN{function},HS0,MD1")));
            steps.push(Step::Write(format!(
                "CO{},AU0,SE0{}",
                u8::from(common),
                if self.model == Model::Hp5334A {
                    ",TR1"
                } else {
                    ""
                }
            )));
            let mut levels = [0.0; 2];
            for channel in [1, 2] {
                if let Some(CounterConfigureInput {
                    level_volts,
                    slope,
                    coupling,
                    low_pass_enabled,
                    attenuation,
                    ..
                }) = self.inputs.get(&channel)
                {
                    let path = if channel == 1 { "A" } else { "B" };
                    levels[(channel - 1) as usize] = *level_volts;
                    if !common || channel == 1 {
                        steps.push(Step::Write(format!(
                            "{path}A{}",
                            u8::from(*coupling == SignalCoupling::Ac)
                        )));
                    }
                    steps.push(Step::Write(format!(
                        "{path}X{}",
                        u8::from(*attenuation == 10.0)
                    )));
                    if channel == 1 {
                        steps.push(Step::Write(format!("FI{}", u8::from(*low_pass_enabled))));
                    }
                    steps.push(Step::Write(format!(
                        "{path}S{}",
                        u8::from(*slope == EdgeSlope::Negative)
                    )));
                    steps.push(Step::Write(format!("{path}T{level_volts:+.2}")));
                }
            }
            steps.push(Step::ReadStatus {
                check: Check::Status,
                timeout: std::time::Duration::from_secs(5),
            });
            steps.push(Step::MutatingQuery(
                "FN13".into(),
                Check::Levels(levels[0], levels[1]),
            ));
        }
        let gate = self
            .gate
            .map(|s| format!("GA{},", crate::qualified_scpi::real12(s)))
            .unwrap_or_default();
        // Explicit CO0 prevents a prior common TINT from redirecting a later B measurement.
        let route = if ti || self.channel == 2 || self.common || !self.inputs.is_empty() {
            format!("CO{},", u8::from(common))
        } else {
            String::new()
        };
        if self.inputs.is_empty() {
            steps.push(Step::MutatingQuery(
                format!("FN{function},{route}HS0,MD1,WA1,{gate}RE"),
                Check::Value(unit, ti),
            ));
        } else {
            steps.push(Step::Write(
                format!(
                    "FN{function},{route}HS0,MD1,WA1,{}",
                    gate.trim_end_matches(',')
                )
                .trim_end_matches(',')
                .into(),
            ));
            steps.push(Step::ReadStatus {
                check: Check::Status,
                timeout: std::time::Duration::from_secs(5),
            });
            steps.push(Step::MutatingQuery("RE".into(), Check::Value(unit, ti)));
        }
        Ok(steps)
    }
    fn decode(&self, c: Check, b: &str) -> Result<Option<CatalogReply>> {
        match c {
            Check::Status => Err(error(
                ErrorKind::DriverContractViolation,
                "binary status decoder required",
            )),
            Check::Value(unit, ti) => {
                let q = parse(b, unit)?;
                if ti
                    && q.status == MeasurementStatus::Valid
                    && !(-1e-9..=1000.0).contains(&q.value)
                {
                    return Err(error(
                        ErrorKind::Device,
                        "TINT outside manual interval range",
                    ));
                }
                Ok(Some(CatalogReply::Quantity(q)))
            }
            Check::Levels(a, z) => {
                let (left, right) = b
                    .split_once(',')
                    .ok_or_else(|| error(ErrorKind::Parse, "FN13 requires split A/B levels"))?;
                let parse_level = |field: &str, prefix: &str| -> Result<f64> {
                    let s = field
                        .strip_prefix(prefix)
                        .ok_or_else(|| error(ErrorKind::Parse, "FN13 channel label"))?;
                    if !(3..=7).contains(&s.len())
                        || !matches!(s.as_bytes()[0], b'+' | b'-')
                        || !s[1..].split_once('.').is_some_and(|(a, b)| {
                            !a.is_empty()
                                && a.len() <= 2
                                && !b.is_empty()
                                && b.len() <= 2
                                && a.bytes().chain(b.bytes()).all(|x| x.is_ascii_digit())
                        })
                    {
                        return Err(error(ErrorKind::Parse, "FN13 exact signed level grammar"));
                    }
                    crate::qualified_scpi::decimal(s)
                };
                if parse_level(left, "A ")? != a || parse_level(right, "B ")? != z {
                    return Err(error(ErrorKind::Device, "FN13 level mismatch"));
                }
                Ok(None)
            }
        }
    }
    fn decode_bytes(&self, c: Check, b: &[u8]) -> Result<Option<CatalogReply>> {
        if !matches!(c, Check::Status) || b.len() != 1 || b[0] & 0x82 != 0 {
            return Err(error(ErrorKind::Parse, "invalid HP5334 serial status"));
        }
        if b[0] & 0x3c != 0 {
            return Err(error(
                ErrorKind::Device,
                "HP5334 native setting error/local/failure/no-oscillator",
            ));
        }
        Ok(None)
    }
    fn invalidate(&mut self) {
        self.channel = 1;
        self.gate = None;
        self.common = false;
        self.inputs.clear();
    }
    fn commit(&mut self, r: &CatalogRequest) {
        match r {
            CatalogRequest::CounterMeasureTimeInterval { stop_channel, .. } => {
                self.common = *stop_channel == 1
            }
            CatalogRequest::CounterMeasureFrequency | CatalogRequest::CounterMeasurePeriod => {
                self.common = false
            }
            CatalogRequest::Reset => self.invalidate(),
            CatalogRequest::CounterSelectChannel { channel } => self.channel = *channel,
            CatalogRequest::CounterSetGateTime { seconds } => self.gate = Some(*seconds),
            CatalogRequest::CounterConfigureInput { channel, .. } => {
                self.inputs.insert(*channel, r.clone());
            }
            _ => {}
        }
    }
}
fn parse(body: &str, unit: Unit) -> Result<Quantity> {
    let bad = || {
        error(
            ErrorKind::Parse,
            "invalid HP5334 native ASCII measurement record",
        )
    };
    if body == "O+9.99999999999E+99" {
        return Ok(Quantity {
            value: 0.0,
            unit,
            status: MeasurementStatus::Overload,
        });
    }
    let expected = if unit == Unit::Hertz { b'F' } else { b'S' };
    let b = body.as_bytes();
    if b.len() > 19
        || b.first() != Some(&expected)
        || !b.iter().all(|c| c.is_ascii() && !c.is_ascii_control())
    {
        return Err(bad());
    }
    let field = &body[1..];
    let number = field.trim_start_matches(' ');
    if field.starts_with(' ') && number == "0E+00" {
        return Ok(Quantity {
            value: 0.0,
            unit,
            status: MeasurementStatus::Valid,
        });
    }
    if b.len() != 19 {
        return Err(bad());
    }
    let n = number.as_bytes();
    if n.len() < 6 || !matches!(n[0], b'+' | b'-') || !n[1].is_ascii_digit() {
        return Err(bad());
    }
    let exponent = n.len() - 4;
    if n[exponent] != b'E'
        || !matches!(n[exponent + 1], b'+' | b'-')
        || !n[exponent + 2..].iter().all(u8::is_ascii_digit)
    {
        return Err(bad());
    }
    if exponent != 2
        && (exponent < 4 || n[2] != b'.' || !n[3..exponent].iter().all(u8::is_ascii_digit))
    {
        return Err(bad());
    }
    let value: f64 = number.parse().map_err(|_| bad())?;
    if !value.is_finite() {
        return Err(bad());
    }
    Ok(Quantity {
        value,
        unit,
        status: MeasurementStatus::Valid,
    })
}
