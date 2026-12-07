//! Mainframe-owned channel switching and commissioned static byte IO.
use crate::message_backend::{self as tx, error, Engine, Step};
use instrument_api::{catalog::*, *};
use instrument_scpi::Connector;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Module {
    Unknown,
    Hp34937A,
    Hp34922A,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Unknown,
    Input,
    Output,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commissioning {
    Unknown,
    NoAutonomousActionsConfirmed,
}
#[derive(Clone, Debug)]
pub struct SwitchChannel {
    pub channel: u32,
    pub slot: u8,
    pub local: u16,
    pub module: Module,
}
#[derive(Clone, Debug)]
pub struct DigitalPort {
    pub port: u32,
    pub slot: u8,
    pub local: u16,
    pub direction: Direction,
}
#[derive(Clone, Debug)]
pub struct CounterChannel {
    pub channel: u32,
    pub slot: u8,
    pub local: u16,
}
#[derive(Clone, Debug)]
pub struct ClockModule {
    pub module: u32,
    pub slot: u8,
}
#[derive(Clone, Debug)]
pub struct Configuration {
    pub commissioning: Commissioning,
    pub switches: Vec<SwitchChannel>,
    pub ports: Vec<DigitalPort>,
    pub clocks: Vec<ClockModule>,
    pub counters: Vec<CounterChannel>,
    /// Explicit permission to affect all eligible relay cards in the chassis, beyond bound views.
    pub chassis_open_all_authorized: bool,
    /// Whole-chassis ABus scope is independently commissioned; defaults must be false.
    pub chassis_analog_bus_open_all_authorized: bool,
}
#[derive(Clone, Debug)]
pub struct Binding {
    pub endpoint: Endpoint,
    pub configuration: Configuration,
}
#[derive(Clone)]
pub struct Factory {
    routes: BTreeMap<(String, String), Core>,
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
            "Nonempty commissioned scpi endpoint required",
        ));
    }
    Ok(())
}
impl Factory {
    pub fn new(bindings: Vec<Binding>, connector: Arc<dyn Connector>) -> Result<Self> {
        if bindings.is_empty() || bindings.len() > 4096 {
            return Err(error(ErrorKind::InvalidArgument, "Bind1..4096 mainframes"));
        }
        let mut routes = BTreeMap::new();
        for binding in bindings {
            endpoint(&binding.endpoint)?;
            let core = Core::new(binding.configuration)?;
            if routes
                .insert(tx::endpoint_key(&binding.endpoint), core)
                .is_some()
            {
                return Err(error(ErrorKind::InvalidArgument, "Duplicate endpoint"));
            }
        }
        Ok(Self {
            routes,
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
        let core = self
            .routes
            .get(&tx::endpoint_key(&context.candidate.endpoint))
            .ok_or_else(|| error(ErrorKind::InvalidArgument, "Unbound mainframe"))?;
        if !context.required.is_subset(&core.operations()) {
            return Err(error(
                ErrorKind::UnsupportedOperation,
                "Required operation unavailable on selected mainframe",
            ));
        }
        Ok(core.clone())
    }
}
impl instrument_scpi::ScpiFactoryInspection for Factory {
    fn inspect_numeric_channels(
        &self,
        context: &OpenContext<'_>,
        declared: instrument_scpi::MessageCapabilities,
    ) -> Result<Option<instrument_scpi::NumericChannelInventory>> {
        self.inspect_operations(context, declared)?;
        instrument_scpi::NumericChannelInventory::new(
            self.selected(context)?.switches.keys().copied(),
        )
        .map(Some)
    }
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
            id: "keysight.34980a".into(),
            contract_major: CONTRACT_MAJOR,
            rules: ["Agilent Technologies", "Keysight Technologies"]
                .into_iter()
                .map(|m| MatchRule::ExactIdentity {
                    scheme: "scpi".into(),
                    manufacturer: m.into(),
                    model: "34980A".into(),
                })
                .collect(),
            operations: self.routes.values().flat_map(Engine::operations).collect(),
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
struct Core {
    clocks: BTreeMap<u32, u8>,
    counters: BTreeMap<u32, u16>,
    batch_closed: std::sync::Mutex<bool>,
    global_open: bool,
    global_abus: bool,
    thresholds: std::sync::Mutex<BTreeMap<u32, f64>>,
    totalizing: std::sync::Mutex<BTreeSet<u32>>,
    switches: BTreeMap<u32, u16>,
    ports: BTreeMap<u32, (u16, Direction)>,
}
impl Clone for Core {
    fn clone(&self) -> Self {
        Self {
            clocks: self.clocks.clone(),
            counters: self.counters.clone(),
            switches: self.switches.clone(),
            ports: self.ports.clone(),
            batch_closed: std::sync::Mutex::new(true),
            global_open: self.global_open,
            global_abus: self.global_abus,
            thresholds: Default::default(),
            totalizing: Default::default(),
        }
    }
}
impl Core {
    fn new(config: Configuration) -> Result<Self> {
        let bad = || {
            error(
                ErrorKind::InvalidArgument,
                "Require commissioned valid, unique slot/channel inventory",
            )
        };
        if config.commissioning != Commissioning::NoAutonomousActionsConfirmed
            || config.switches.len() > 624
            || config.ports.len() > 64
            || config.counters.len() > 16
            || config.clocks.len() > 8
            || config.switches.is_empty()
                && config.ports.is_empty()
                && config.clocks.is_empty()
                && config.counters.is_empty()
        {
            return Err(bad());
        }
        let mut core = Self {
            clocks: BTreeMap::new(),
            counters: BTreeMap::new(),
            batch_closed: std::sync::Mutex::new(true),
            global_open: config.chassis_open_all_authorized,
            global_abus: config.chassis_analog_bus_open_all_authorized
                && config.switches.iter().any(|x| x.module == Module::Hp34922A),
            thresholds: Default::default(),
            totalizing: Default::default(),
            switches: BTreeMap::new(),
            ports: BTreeMap::new(),
        };
        let mut slots = BTreeMap::new();
        let mut physical = BTreeSet::new();
        for entry in config.switches {
            if entry.channel == 0
                || !(1..=8).contains(&entry.slot)
                || !match entry.module {
                    Module::Hp34937A => (1..=32).contains(&entry.local),
                    Module::Hp34922A => {
                        (1..=70).contains(&entry.local)
                            || (911..=914).contains(&entry.local)
                            || (921..=924).contains(&entry.local)
                    }
                    _ => false,
                }
            {
                return Err(bad());
            }
            let kind = if entry.module == Module::Hp34937A {
                1
            } else {
                2
            };
            if slots
                .insert(entry.slot, kind)
                .is_some_and(|old| old != kind)
            {
                return Err(bad());
            }
            let native = 1000 * u16::from(entry.slot) + entry.local;
            if !physical.insert(native) || core.switches.insert(entry.channel, native).is_some() {
                return Err(bad());
            }
        }
        for entry in config.ports {
            if entry.port == 0
                || !(1..=8).contains(&entry.slot)
                || !matches!(entry.local,101..=104|201..=204)
                || !matches!(entry.direction, Direction::Input | Direction::Output)
            {
                return Err(bad());
            }
            if slots.insert(entry.slot, 3).is_some_and(|old| old != 3) {
                return Err(bad());
            }
            let native = 1000 * u16::from(entry.slot) + entry.local;
            if !physical.insert(native)
                || core
                    .ports
                    .insert(entry.port, (native, entry.direction))
                    .is_some()
            {
                return Err(bad());
            }
        }
        let mut clock_slots = BTreeSet::new();
        for clock in config.clocks {
            if clock.module == 0
                || !(1..=8).contains(&clock.slot)
                || !clock_slots.insert(clock.slot)
                || core.clocks.insert(clock.module, clock.slot).is_some()
                || slots.insert(clock.slot, 3).is_some_and(|k| k != 3)
            {
                return Err(bad());
            }
        }
        for counter in config.counters {
            if counter.channel == 0
                || !(1..=8).contains(&counter.slot)
                || !matches!(counter.local, 301 | 302)
                || slots.insert(counter.slot, 3).is_some_and(|k| k != 3)
            {
                return Err(bad());
            }
            let native = 1000 * u16::from(counter.slot) + counter.local;
            if !physical.insert(native) || core.counters.insert(counter.channel, native).is_some() {
                return Err(bad());
            }
        }
        Ok(core)
    }
}
enum Check {
    NoAutonomous,
    Inactive,
    States(usize),
    Status,
    Exact(f64),
    Text(&'static str),
    Counter(Unit, bool),
    Totalize(u16),
    Clock(Unit),
    ClockProgram(f64, f64),
    State,
    Width,
    Direction(Direction),
    Polarity,
    Handshake,
    Disabled,
    Threshold,
    Drive,
    Level,
    Byte,
}
fn query(command: &str, address: u16, check: Check) -> Step<Check> {
    Step::Query(format!("{command} (@{address})"), check)
}
impl Engine for Core {
    type Check = Check;
    fn operations(&self) -> BTreeSet<Operation> {
        let mut values = BTreeSet::new();
        if !self.switches.is_empty() {
            for op in [
                CatalogOperation::SwitchCloseChannel,
                CatalogOperation::SwitchOpenChannel,
                CatalogOperation::SwitchChannelIsClosed,
                CatalogOperation::SwitchCloseChannels,
                CatalogOperation::SwitchOpenChannels,
                CatalogOperation::SwitchChannelsAreClosed,
            ] {
                values.insert(Operation::Catalog(op));
            }
        }
        for (_, direction) in self.ports.values() {
            values.insert(Operation::Catalog(if *direction == Direction::Input {
                CatalogOperation::DigitalIoReadByte
            } else {
                CatalogOperation::DigitalIoWriteByte
            }));
        }
        if self.global_abus {
            values.insert(Operation::Catalog(
                CatalogOperation::SwitchOpenAllAnalogBuses,
            ));
        }
        if self.global_open && !self.switches.is_empty() {
            values.insert(Operation::Catalog(CatalogOperation::SwitchOpenAll));
        }
        if !self.clocks.is_empty() {
            for op in [
                CatalogOperation::DigitalIoSetClockFrequency,
                CatalogOperation::DigitalIoProgramClockFrequency,
                CatalogOperation::DigitalIoReadClockFrequency,
                CatalogOperation::DigitalIoSetClockLevel,
                CatalogOperation::DigitalIoReadClockLevel,
                CatalogOperation::DigitalIoSetClockEnabled,
                CatalogOperation::DigitalIoReadClockEnabled,
            ] {
                values.insert(Operation::Catalog(op));
            }
        }
        if !self.counters.is_empty() {
            for op in [
                CatalogOperation::CounterMeasureFrequencyChannel,
                CatalogOperation::CounterMeasurePeriodChannel,
                CatalogOperation::CounterMeasurePulseWidthChannel,
                CatalogOperation::CounterMeasureDutyCycleChannel,
                CatalogOperation::CounterReadTotalizeChannel,
                CatalogOperation::CounterSetInputThreshold,
            ] {
                values.insert(Operation::Catalog(op));
            }
        }
        values.insert(Operation::Catalog(CatalogOperation::DeviceClear));
        values.insert(Operation::Catalog(CatalogOperation::ClearStatus));
        values
    }
    fn requirements(&self, op: CatalogOperation) -> instrument_scpi::MessageCapabilities {
        instrument_scpi::MessageCapabilities {
            addressed_clear: op == CatalogOperation::DeviceClear,
            max_body_bytes: if op == CatalogOperation::DeviceClear {
                0
            } else {
                256
            },
            exclusive_session: true,
            ..Default::default()
        }
    }
    fn prepare(&self, r: &CatalogRequest) -> Result<Vec<Step<Check>>> {
        if matches!(r, CatalogRequest::DeviceClear) {
            return Ok(vec![Step::DeviceClear]);
        }
        if matches!(r, CatalogRequest::ClearStatus) {
            return Ok(vec![
                Step::Write("*CLS".into()),
                Step::Query("*STB?".into(), Check::Status),
            ]);
        }
        if matches!(r, CatalogRequest::SwitchOpenAllAnalogBuses) {
            if !self.global_abus {
                return Err(error(ErrorKind::UnsupportedOperation,"independent whole-chassis analog bus authority and eligible mux inventory required"));
            }
            return Ok(vec![
                Step::Query("*STB?".into(), Check::Status),
                Step::Query(":STAT:OPER:COND?".into(), Check::NoAutonomous),
                Step::Query(":ROUT:MON:STAT?".into(), Check::Inactive),
                Step::Query(":SYST:ABUS:INT:SIM?".into(), Check::Inactive),
                Step::Write(":ROUT:OPEN:ABUS ALL".into()),
                Step::Query("*OPC?".into(), Check::Exact(1.0)),
                Step::Query("*STB?".into(), Check::Status),
            ]);
        }
        let actions = self.plans(r)?;
        let mut steps = vec![Step::Query("*STB?".into(), Check::Status)];
        if matches!(
            r,
            CatalogRequest::SwitchCloseChannel { .. }
                | CatalogRequest::SwitchOpenChannel { .. }
                | CatalogRequest::SwitchChannelIsClosed { .. }
                | CatalogRequest::SwitchCloseChannels { .. }
                | CatalogRequest::SwitchOpenChannels { .. }
                | CatalogRequest::SwitchChannelsAreClosed { .. }
                | CatalogRequest::SwitchOpenAll
        ) {
            steps.push(Step::Query(":SYST:ABUS:INT:SIM?".into(), Check::Exact(0.0)));
        }
        for action in actions {
            let relay = matches!(&action,Step::Write(m) if m.starts_with(":ROUT:"));
            steps.push(action);
            if relay {
                steps.push(Step::Query("*OPC?".into(), Check::Exact(1.0)));
                steps.push(Step::Query("*STB?".into(), Check::Status));
            }
        }
        steps.push(Step::Query("*STB?".into(), Check::Status));
        Ok(steps)
    }
    fn commit(&mut self, r: &CatalogRequest) {
        match r {
            CatalogRequest::DeviceClear => {
                self.thresholds.lock().unwrap().clear();
                self.totalizing.lock().unwrap().clear();
            }
            CatalogRequest::CounterSetInputThreshold { channel, volts } => {
                self.thresholds.lock().unwrap().insert(*channel, *volts);
            }
            CatalogRequest::CounterReadTotalizeChannel { channel, .. } => {
                self.totalizing.lock().unwrap().insert(*channel);
            }
            CatalogRequest::CounterMeasureFrequencyChannel { channel, .. }
            | CatalogRequest::CounterMeasurePeriodChannel { channel, .. }
            | CatalogRequest::CounterMeasurePulseWidthChannel { channel, .. }
            | CatalogRequest::CounterMeasureDutyCycleChannel { channel, .. } => {
                self.totalizing.lock().unwrap().remove(channel);
            }
            _ => {}
        }
    }
    fn invalidate(&mut self) {
        self.thresholds.lock().unwrap().clear();
        self.totalizing.lock().unwrap().clear();
    }

    fn decode(&self, check: Check, body: &str) -> Result<Option<CatalogReply>> {
        let parse = || error(ErrorKind::Parse, "Unexpected mainframe response");
        let device = || {
            error(
                ErrorKind::Device,
                "Mainframe state violates commissioned byte policy",
            )
        };
        let token = |expected: &str, known: &[&str]| {
            if body == expected {
                Ok(None)
            } else if known.contains(&body) {
                Err(device())
            } else {
                Err(parse())
            }
        };
        match check {
            Check::States(count) => {
                let states = body.split(',').collect::<Vec<_>>();
                if states.len() != count || states.iter().any(|v| !matches!(*v, "0" | "1")) {
                    return Err(parse());
                }
                let mut all = self.batch_closed.lock().unwrap();
                *all &= states.iter().all(|v| *v == "1");
                Ok(Some(CatalogReply::Boolean(*all)))
            }
            Check::Inactive => {
                let n = crate::qualified_scpi::decimal(body)?;
                if ![0.0, 1.0].contains(&n) {
                    return Err(error(ErrorKind::Parse, "expected boolean status"));
                }
                if n != 0.0 {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "active monitor or simulated ABus forbids chassis open",
                    ));
                }
                Ok(None)
            }
            Check::NoAutonomous => {
                let value = crate::qualified_scpi::decimal(body)?;
                if !(0.0..=65535.0).contains(&value) || value.fract() != 0.0 {
                    return Err(error(
                        ErrorKind::Parse,
                        "invalid operation condition register",
                    ));
                }
                if value as u16 & ((1 << 4) | (1 << 5) | (1 << 14)) != 0 {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "active scan/wait/sequence forbids chassis ABus open",
                    ));
                }
                Ok(None)
            }
            Check::Status => {
                let text = body.strip_prefix('+').unwrap_or(body);
                if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(parse());
                }
                let status = text.parse::<u8>().map_err(|_| parse())?;
                if status & 4 != 0 {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Mainframe reports queued errors; inspect diagnostics",
                    ));
                }
                Ok(None)
            }
            Check::Exact(expected) => {
                if crate::qualified_scpi::decimal(body)? != expected {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Text(expected) => {
                if body != expected {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Counter(unit, period) => {
                let value = crate::qualified_scpi::decimal(body)?;
                if value == 9.91e37
                    || value.abs() >= 1e30
                    || if unit == Unit::Percent {
                        !(0.0..=100.0).contains(&value)
                    } else {
                        value <= 0.0 || period && value < 1e-7 || unit == Unit::Hertz && value > 1e7
                    }
                {
                    return Err(device());
                }
                Ok(Some(CatalogReply::Quantity(Quantity {
                    value,
                    unit,
                    status: MeasurementStatus::Valid,
                })))
            }
            Check::Totalize(address) => {
                Ok(Some(CatalogReply::Count(totalize_count(body, address)?)))
            }
            Check::ClockProgram(expected, tolerance) => {
                let value = crate::qualified_scpi::decimal(body)?;
                if !(10.0..=20e6).contains(&value) || (value - expected).abs() > tolerance {
                    return Err(error(
                        ErrorKind::Device,
                        "Realized clock frequency exceeds caller tolerance",
                    ));
                }
                Ok(Some(CatalogReply::Quantity(Quantity {
                    value,
                    unit: Unit::Hertz,
                    status: MeasurementStatus::Valid,
                })))
            }
            Check::Clock(unit) => {
                let value = crate::qualified_scpi::decimal(body)?;
                if !value.is_finite()
                    || if unit == Unit::Hertz {
                        !(10.0..=20e6).contains(&value)
                    } else {
                        !(1.66..=5.0).contains(&value) || value != (value * 50.0).round() / 50.0
                    }
                {
                    return Err(parse());
                }
                Ok(Some(CatalogReply::Quantity(Quantity {
                    value,
                    unit,
                    status: MeasurementStatus::Valid,
                })))
            }
            Check::State => match body {
                "0" => Ok(Some(CatalogReply::Boolean(false))),
                "1" => Ok(Some(CatalogReply::Boolean(true))),
                _ => Err(parse()),
            },
            Check::Width => token("1", &["2", "4"]),
            Check::Direction(direction) => token(
                if direction == Direction::Input {
                    "INP"
                } else {
                    "OUTP"
                },
                &["INP", "OUTP"],
            ),
            Check::Polarity => token("NORM", &["INV"]),
            Check::Handshake => token("HIMP", &["OFF", "ON"]),
            Check::Disabled => token("0", &["1"]),
            Check::Drive => token("ACT", &["OCOL"]),
            Check::Threshold | Check::Level => {
                let value = crate::qualified_scpi::decimal(body)?;
                if value.abs() >= 1e30 {
                    return Err(parse());
                }
                if value
                    != if matches!(check, Check::Threshold) {
                        2.5
                    } else {
                        3.3
                    }
                {
                    return Err(device());
                }
                Ok(None)
            }
            Check::Byte => {
                if !body.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(parse());
                }
                let value = body
                    .parse::<u32>()
                    .ok()
                    .filter(|v| *v <= 255)
                    .ok_or_else(parse)?;
                Ok(Some(CatalogReply::Count(value)))
            }
        }
    }
}

/// Physical slot/local notation, never a logical alias or raw SCPI fragment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelAddress {
    slot: u8,
    local: u16,
}
impl ChannelAddress {
    pub fn new(slot: u8, local: u16) -> Result<Self> {
        if !(1..=8).contains(&slot) || !(1..=999).contains(&local) {
            return Err(error(
                ErrorKind::InvalidArgument,
                "require slot1..8/local1..999",
            ));
        }
        Ok(Self { slot, local })
    }
    pub fn from_native(native: u32) -> Result<Self> {
        if native > 8999 {
            return Err(error(
                ErrorKind::InvalidArgument,
                "native channel outside slot1..8",
            ));
        }
        Self::new((native / 1000) as u8, (native % 1000) as u16)
    }
    /// `s911` from a manual needs an explicit slot. No `s` appears on wire.
    pub fn from_slot_notation(slot: u8, local: &str) -> Result<Self> {
        let b = local.as_bytes();
        if !(2..=4).contains(&b.len())
            || !matches!(b[0], b's' | b'S')
            || !b[1..].iter().all(u8::is_ascii_digit)
        {
            return Err(error(
                ErrorKind::InvalidArgument,
                "invalid manual slot notation",
            ));
        }
        Self::new(
            slot,
            local[1..]
                .parse::<u16>()
                .map_err(|_| error(ErrorKind::InvalidArgument, "invalid local channel"))?,
        )
    }
    pub fn slot(self) -> u8 {
        self.slot
    }
    pub fn local(self) -> u16 {
        self.local
    }
    pub fn native(self) -> u32 {
        1000 * u32::from(self.slot) + u32::from(self.local)
    }
    pub fn switch(self, module: Module, logical_channel: Option<u32>) -> SwitchChannel {
        SwitchChannel {
            channel: logical_channel.unwrap_or(self.native()),
            slot: self.slot,
            local: self.local,
            module,
        }
    }
}

impl Core {
    fn plans(&self, request: &CatalogRequest) -> Result<Vec<Step<Check>>> {
        use CatalogRequest::*;
        match request {
            CounterMeasureFrequencyChannel { channel, .. }
            | CounterMeasurePeriodChannel { channel, .. }
            | CounterMeasurePulseWidthChannel { channel, .. }
            | CounterMeasureDutyCycleChannel { channel, .. }
            | CounterReadTotalizeChannel { channel, .. }
            | CounterSetInputThreshold { channel, .. } => {
                let address = self
                    .counters
                    .get(channel)
                    .ok_or_else(|| error(ErrorKind::InvalidArgument, "unbound34950counter"))?;
                if let CounterSetInputThreshold { volts, .. } = request {
                    if !(0.0..=3.0).contains(volts) || *volts != (*volts * 50.0).round() / 50.0 {
                        return Err(error(
                            ErrorKind::InvalidArgument,
                            "threshold outside0..3V/20mVgrid",
                        ));
                    }
                    return Ok(vec![
                        Step::Write(format!(
                            ":COUN:THR:VOLT {},(@{address})",
                            crate::qualified_scpi::real12(*volts)
                        )),
                        Step::Query(
                            format!(":COUN:THR:VOLT? (@{address})"),
                            Check::Exact(*volts),
                        ),
                    ]);
                }
                let mut actions = Vec::new();
                if let CounterReadTotalizeChannel { reset_after, .. } = request {
                    if !self.totalizing.lock().unwrap().contains(channel) {
                        actions.push(Step::Write(format!(":CONF:COUN:TOT READ,(@{address})")));
                        if let Some(v) = self.thresholds.lock().unwrap().get(channel) {
                            actions.push(Step::Write(format!(
                                ":COUN:THR:VOLT {},(@{address})",
                                crate::qualified_scpi::real12(*v)
                            )));
                        }
                    }
                    let token = if *reset_after { "RRES" } else { "READ" };
                    actions.extend([
                        Step::Query(format!(":COUN:FUNC? (@{address})"), Check::Text("TOT")),
                        Step::Query(
                            format!(":COUN:THR:VOLT? (@{address})"),
                            Check::Exact(
                                self.thresholds
                                    .lock()
                                    .unwrap()
                                    .get(channel)
                                    .copied()
                                    .unwrap_or(2.5),
                            ),
                        ),
                        Step::Query(format!(":COUN:GATE:SOUR? (@{address})"), Check::Text("INT")),
                        Step::Write(format!(":COUN:TOT:TYPE {token},(@{address})")),
                        Step::Query(format!(":COUN:TOT:TYPE? (@{address})"), Check::Text(token)),
                        Step::Query("*STB?".into(), Check::Status),
                        Step::MutatingQuery(
                            format!(":COUN:TOT:DATA? (@{address})"),
                            Check::Totalize(*address),
                        ),
                    ]);
                    return Ok(actions);
                }
                let (function, gate, unit) = match request {
                    CounterMeasureFrequencyChannel { gate_seconds, .. } => {
                        ("FREQ", *gate_seconds, Unit::Hertz)
                    }
                    CounterMeasurePeriodChannel { gate_seconds, .. } => {
                        ("PER", *gate_seconds, Unit::Second)
                    }
                    CounterMeasurePulseWidthChannel { gate_seconds, .. } => {
                        ("PWID", *gate_seconds, Unit::Second)
                    }
                    CounterMeasureDutyCycleChannel { gate_seconds, .. } => {
                        ("DCYC", *gate_seconds, Unit::Percent)
                    }
                    _ => unreachable!(),
                };
                if !(1e-7..=10.0).contains(&gate)
                    || gate != (gate * 20_000_000.0).round() / 20_000_000.0
                {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "counter gate outside100ns..10s/50nsgrid",
                    ));
                }
                actions.push(Step::Write(format!(
                    ":CONF:COUN:{function} {},(@{address})",
                    crate::qualified_scpi::real12(gate)
                )));
                let threshold = self
                    .thresholds
                    .lock()
                    .unwrap()
                    .get(channel)
                    .copied()
                    .unwrap_or(2.5);
                if threshold != 2.5 {
                    actions.push(Step::Write(format!(
                        ":COUN:THR:VOLT {},(@{address})",
                        crate::qualified_scpi::real12(threshold)
                    )));
                }
                actions.extend([
                    Step::Query(
                        format!(":COUN:THR:VOLT? (@{address})"),
                        Check::Exact(threshold),
                    ),
                    Step::Query(format!(":COUN:FUNC? (@{address})"), Check::Text(function)),
                    Step::Query(format!(":COUN:GATE:SOUR? (@{address})"), Check::Text("INT")),
                    Step::Query(format!(":COUN:GATE:TIME? (@{address})"), Check::Exact(gate)),
                    Step::Query("*STB?".into(), Check::Status),
                    Step::Write(format!(":COUN:INIT (@{address})")),
                    Step::Query(
                        format!(":COUN:DATA? (@{address})"),
                        Check::Counter(unit, function == "PER"),
                    ),
                ]);
                Ok(actions)
            }
            SwitchOpenAll => Ok(vec![Step::Write(":ROUT:OPEN:ALL ALL".into())]),
            SwitchCloseChannels { channels }
            | SwitchOpenChannels { channels }
            | SwitchChannelsAreClosed { channels } => {
                let addresses = channels
                    .channels()
                    .iter()
                    .map(|c| {
                        self.switches.get(c).copied().ok_or_else(|| {
                            error(ErrorKind::InvalidArgument, "Unbound switch channel")
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                *self.batch_closed.lock().unwrap() = true;
                Ok(addresses
                    .chunks(64)
                    .map(|chunk| {
                        let list = chunk
                            .iter()
                            .map(u16::to_string)
                            .collect::<Vec<_>>()
                            .join(",");
                        match request {
                            SwitchCloseChannels { .. } => {
                                Step::Write(format!(":ROUT:CLOS (@{list})"))
                            }
                            SwitchOpenChannels { .. } => {
                                Step::Write(format!(":ROUT:OPEN (@{list})"))
                            }
                            _ => Step::Query(
                                format!(":ROUT:CLOS? (@{list})"),
                                Check::States(chunk.len()),
                            ),
                        }
                    })
                    .collect())
            }
            DigitalIoProgramClockFrequency { module, .. }
            | DigitalIoSetClockFrequency { module, .. }
            | DigitalIoReadClockFrequency { module }
            | DigitalIoSetClockLevel { module, .. }
            | DigitalIoReadClockLevel { module }
            | DigitalIoSetClockEnabled { module, .. }
            | DigitalIoReadClockEnabled { module } => {
                let slot = self.clocks.get(module).ok_or_else(|| {
                    error(ErrorKind::InvalidArgument, "Unbound 34950A clock module")
                })?;
                let bad = || {
                    error(
                        ErrorKind::InvalidArgument,
                        "Clock setting outside documented range/grid",
                    )
                };
                Ok(match request {
                    DigitalIoProgramClockFrequency {
                        hz, maximum_error, ..
                    } => {
                        if !(10.0..=20e6).contains(hz) {
                            return Err(bad());
                        }
                        vec![
                            Step::Write(format!(
                                ":SOUR:MOD:CLOC:FREQ {},{slot}",
                                crate::qualified_scpi::real12(*hz)
                            )),
                            Step::Query(
                                format!(":SOUR:MOD:CLOC:FREQ? {slot}"),
                                Check::ClockProgram(*hz, *maximum_error),
                            ),
                        ]
                    }
                    DigitalIoSetClockFrequency { hz, .. } => {
                        if !hz.is_finite() || !(10.0..=20e6).contains(hz) {
                            return Err(bad());
                        }
                        vec![
                            Step::Write(format!(
                                ":SOUR:MOD:CLOC:FREQ {},{slot}",
                                crate::qualified_scpi::real12(*hz)
                            )),
                            Step::Query(
                                format!(":SOUR:MOD:CLOC:FREQ? {slot}"),
                                Check::Clock(Unit::Hertz),
                            ),
                        ]
                    }
                    DigitalIoReadClockFrequency { .. } => vec![Step::Query(
                        format!(":SOUR:MOD:CLOC:FREQ? {slot}"),
                        Check::Clock(Unit::Hertz),
                    )],
                    DigitalIoSetClockLevel { volts, .. } => {
                        if !volts.is_finite()
                            || !(1.66..=5.0).contains(volts)
                            || *volts != (*volts * 50.0).round() / 50.0
                        {
                            return Err(bad());
                        }
                        vec![
                            Step::Write(format!(
                                ":SOUR:MOD:CLOC:LEV {},{slot}",
                                crate::qualified_scpi::real12(*volts)
                            )),
                            Step::Query(
                                format!(":SOUR:MOD:CLOC:LEV? {slot}"),
                                Check::Exact(*volts),
                            ),
                        ]
                    }
                    DigitalIoReadClockLevel { .. } => vec![Step::Query(
                        format!(":SOUR:MOD:CLOC:LEV? {slot}"),
                        Check::Clock(Unit::Volt),
                    )],
                    DigitalIoSetClockEnabled { enabled, .. } => vec![
                        Step::Write(format!(
                            ":SOUR:MOD:CLOC:STAT {},{slot}",
                            if *enabled { "ON" } else { "OFF" }
                        )),
                        Step::Query(
                            format!(":SOUR:MOD:CLOC:STAT? {slot}"),
                            Check::Exact(if *enabled { 1.0 } else { 0.0 }),
                        ),
                    ],
                    _ => vec![Step::Query(
                        format!(":SOUR:MOD:CLOC:STAT? {slot}"),
                        Check::State,
                    )],
                })
            }
            SwitchCloseChannel { channel }
            | SwitchOpenChannel { channel }
            | SwitchChannelIsClosed { channel } => {
                let address = self
                    .switches
                    .get(channel)
                    .ok_or_else(|| error(ErrorKind::InvalidArgument, "Unbound switch channel"))?;
                Ok(vec![match request {
                    SwitchCloseChannel { .. } => Step::Write(format!(":ROUT:CLOS (@{address})")),
                    SwitchOpenChannel { .. } => Step::Write(format!(":ROUT:OPEN (@{address})")),
                    _ => query(":ROUT:CLOS?", *address, Check::State),
                }])
            }
            DigitalIoReadByte { port } | DigitalIoWriteByte { port, .. } => {
                let (address, direction) = *self
                    .ports
                    .get(port)
                    .ok_or_else(|| error(ErrorKind::InvalidArgument, "Unbound digital port"))?;
                let read = matches!(request, DigitalIoReadByte { .. });
                if read != (direction == Direction::Input) {
                    return Err(error(
                        ErrorKind::InvalidArgument,
                        "Operation unavailable for this frozen port direction",
                    ));
                }
                if let DigitalIoWriteByte { value, .. } = request {
                    if *value > 255 {
                        return Err(error(ErrorKind::InvalidArgument, "Byte must be0..255"));
                    }
                }
                let bank = address / 1000 * 1000 + if address % 1000 < 200 { 101 } else { 201 };
                let mut steps: Vec<_> = (bank..bank + 4)
                    .map(|a| query(":CONF:DIG:WIDT?", a, Check::Width))
                    .collect();
                steps.extend([
                    query(":CONF:DIG:DIR?", address, Check::Direction(direction)),
                    query(":CONF:DIG:POL?", address, Check::Polarity),
                    query(":CONF:DIG:HAND:STAT?", bank, Check::Handshake),
                    query(":SENS:DIG:MEM:ENAB?", bank, Check::Disabled),
                    query(":SOUR:DIG:MEM:ENAB?", bank, Check::Disabled),
                ]);
                if read {
                    steps.extend([
                        query(":SENS:DIG:THR?", address, Check::Threshold),
                        Step::Query(
                            format!(":SENS:DIG:DATA:BYTE? DEC,(@{address})"),
                            Check::Byte,
                        ),
                    ]);
                } else {
                    steps.extend([
                        query(":SOUR:DIG:DRIV?", address, Check::Drive),
                        query(":SOUR:DIG:LEV?", address, Check::Level),
                    ]);
                    if let DigitalIoWriteByte { value, .. } = request {
                        steps.push(Step::Write(format!(
                            ":SOUR:DIG:DATA:BYTE {value},(@{address})"
                        )));
                    }
                }
                Ok(steps)
            }
            _ => Err(error(
                ErrorKind::UnsupportedOperation,
                "Operation outside mainframe subset",
            )),
        }
    }
}

/// Optional FORMAT metadata is parsed without issuing DMM-only FORMAT commands.
fn totalize_count(body: &str, address: u16) -> Result<u32> {
    let parse = || {
        error(
            ErrorKind::Parse,
            "Malformed totalizer count or optional metadata",
        )
    };
    let parts = body.split(',').collect::<Vec<_>>();
    if parts.len() > 9 {
        return Err(parse());
    }
    let count = exact_count(parts[0])?;
    let mut i = 1;
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|v| v.is_ascii_digit());
    let uint = |t: &str| -> Result<u32> {
        if !digits(t) {
            return Err(parse());
        }
        t.parse::<u32>().map_err(|_| parse())
    };
    let fixed = |t: &str| -> Result<f64> {
        let (a, z) = t.split_once('.').ok_or_else(parse)?;
        if a.len() > 12 || z.len() > 9 || !digits(a) || !digits(z) {
            return Err(parse());
        }
        crate::qualified_scpi::decimal(t)
    };
    if parts.len() - i >= 6 && parts[i].len() == 4 {
        let year = uint(parts[i])?;
        let month = uint(parts[i + 1])?;
        let day = uint(parts[i + 2])?;
        let hour = uint(parts[i + 3])?;
        let minute = uint(parts[i + 4])?;
        let seconds = fixed(parts[i + 5])?;
        if year == 0
            || !(1..=12).contains(&month)
            || hour > 23
            || minute > 59
            || !(0.0..60.0).contains(&seconds)
        {
            return Err(parse());
        }
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            2 => {
                if leap {
                    29
                } else {
                    28
                }
            }
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        if day == 0 || day > days {
            return Err(parse());
        }
        i += 6;
    } else if i < parts.len() && parts[i].contains('.') {
        if fixed(parts[i])? < 0.0 {
            return Err(parse());
        }
        i += 1;
    }
    if i < parts.len() && parts[i].len() == 4 {
        if uint(parts[i])? != u32::from(address) {
            return Err(parse());
        }
        i += 1;
    }
    if i < parts.len() {
        if !["0", "1", "2"].contains(&parts[i]) {
            return Err(parse());
        }
        i += 1;
    }
    if i != parts.len() {
        return Err(parse());
    }
    Ok(count)
}
fn exact_count(body: &str) -> Result<u32> {
    let bad = || {
        error(
            ErrorKind::Parse,
            "Expected exact uint32 decimal/scientific count",
        )
    };
    let text = body.strip_prefix('+').unwrap_or(body);
    let mut ep = text.split(['E', 'e']);
    let mantissa = ep.next().ok_or_else(bad)?;
    let exponent = ep
        .next()
        .map(|e| e.parse::<i32>().map_err(|_| bad()))
        .transpose()?
        .unwrap_or(0);
    if ep.next().is_some() || !(-64..=64).contains(&exponent) {
        return Err(bad());
    }
    let mut parts = mantissa.split('.');
    let integer = parts.next().ok_or_else(bad)?;
    let fraction = parts.next();
    if integer.is_empty()
        || !integer.bytes().all(|b| b.is_ascii_digit())
        || parts.next().is_some()
        || fraction.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(bad());
    }
    let mut digits = format!("{integer}{}", fraction.unwrap_or(""));
    if digits.len() > 64 {
        return Err(bad());
    }
    let shift = exponent - fraction.map(|f| f.len() as i32).unwrap_or(0);
    if shift < 0 {
        let n = (-shift) as usize;
        if n > digits.len() {
            if digits.bytes().any(|b| b != b'0') {
                return Err(bad());
            }
            return Ok(0);
        }
        if !digits[digits.len() - n..].bytes().all(|b| b == b'0') {
            return Err(bad());
        }
        digits.truncate(digits.len() - n);
    }
    let mut value = digits
        .trim_start_matches('0')
        .parse::<u32>()
        .or_else(|_| {
            if digits.bytes().all(|b| b == b'0') {
                Ok(0)
            } else {
                Err(())
            }
        })
        .map_err(|_| bad())?;
    for _ in 0..shift.max(0) {
        value = value.checked_mul(10).ok_or_else(bad)?;
    }
    Ok(value)
}
