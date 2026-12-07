//! Compiled hardware-free composition examples. Scripts are synthetic; the
//! application replaces Script with its commissioned complete-message connector.
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::{
    compose_factories, hp34980 as m, hp3585 as a, qualified_scpi as q, sync_factories,
};
use instrument_runtime::*;
use instrument_testkit::*;
use std::{collections::BTreeSet, sync::Arc};
fn endpoint(scheme: &str) -> Endpoint {
    Endpoint {
        scheme: scheme.into(),
        address: "fixture".into(),
    }
}
fn open(factory: Arc<dyn DriverFactory>, scheme: &str) -> Result<DeviceHandle> {
    let selection = Selection {
        driver_id: Some(factory.descriptor().id),
        ..Selection::default()
    };
    DriverRegistry::new(vec![factory])?.open(
        &Candidate {
            endpoint: endpoint(scheme),
            identity: Identity::default(),
        },
        &selection,
        &BTreeSet::new(),
        ExecutionMode::Sync,
        ConnectionOwnership::Owned,
    )
}
pub fn run() -> Result<()> {
    let script = crate::trusted_script([
        ScriptStep::Query(
            ":MEAS:VOLT:DC? DEF,DEF".into(),
            Ok("+1.25000000E+00".into()),
        ),
        ScriptStep::Close(Ok(())),
    ]);
    let factory = q::Factory::new(
        q::Model::Agilent34401A,
        vec![q::Binding {
            endpoint: endpoint("scpi"),
            commissioning: q::Commissioning::GpibScpiConfirmed,
        }],
        Arc::new(script.clone()),
    )?;
    let handle = open(Arc::new(factory), "scpi")?;
    assert_eq!(Dmm(&handle).measure_voltage_dc(None)?.value, 1.25);
    handle.close(false)?;
    script.assert_complete()?;

    // Reading a frequency setting makes no promise of electrical output-off.
    // Changes require ContinuousSine50OhmVppOutputChangesAuthorized commissioning.
    let script = crate::trusted_script([
        ScriptStep::Query(":FUNC:SHAP?".into(), Ok("SIN".into())),
        ScriptStep::Query(":OUTP:LOAD?".into(), Ok("+5.000000E+01".into())),
        ScriptStep::Query(":VOLT:UNIT?".into(), Ok("VPP".into())),
        ScriptStep::Query(":AM:STAT?".into(), Ok("0".into())),
        ScriptStep::Query(":FM:STAT?".into(), Ok("0".into())),
        ScriptStep::Query(":BM:STAT?".into(), Ok("0".into())),
        ScriptStep::Query(":FSK:STAT?".into(), Ok("0".into())),
        ScriptStep::Query(":SWE:STAT?".into(), Ok("0".into())),
        ScriptStep::Query(":FREQ?".into(), Ok("+1.000000E+03".into())),
        ScriptStep::Close(Ok(())),
    ]);
    let factory = q::Factory::for_33120a(
        vec![q::Binding {
            endpoint: endpoint("scpi"),
            commissioning: q::Commissioning::ContinuousSine50OhmVppOutputChangesAuthorized,
        }],
        Arc::new(script.clone()),
    )?;
    let registry = DriverRegistry::new(compose_factories(
        sync_factories(Arc::new(script.clone()), &Default::default())?,
        vec![Arc::new(factory)],
    )?)?;
    let candidate = |maker: &str| Candidate {
        endpoint: endpoint("scpi"),
        identity: Identity {
            manufacturer: Some(maker.into()),
            model: Some("33120A".into()),
            ..Default::default()
        },
    };
    for maker in ["HP", "Hewlett-Packard", "Agilent Technologies"] {
        assert_eq!(
            registry
                .select(&candidate(maker), &Selection::default())?
                .driver_id,
            "keysight.33120a"
        );
    }
    assert_eq!(script.opens(), 0);
    let handle = registry.open(
        &candidate("HP"),
        &Selection::default(),
        &BTreeSet::new(),
        ExecutionMode::Sync,
        ConnectionOwnership::Owned,
    )?;
    assert_eq!(FunctionGenerator(&handle).read_frequency()?.value, 1000.0);
    handle.close(false)?;
    script.assert_complete()?;

    let script = crate::trusted_script(
        crate::generated_cases::cases()
            .into_iter()
            .find(|c| c.id == "keysight.53132a|E|Frequency-channel-1")
            .unwrap()
            .script,
    );
    let factory = q::Factory::new(
        q::Model::Agilent53132A,
        vec![q::Binding {
            endpoint: endpoint("scpi"),
            commissioning: q::Commissioning::GpibScpiConfirmed,
        }],
        Arc::new(script.clone()),
    )?;
    let handle = open(Arc::new(factory), "scpi")?;
    Counter(&handle).select_channel(1)?;
    Counter(&handle).set_gate_time(0.100)?;
    assert_eq!(Counter(&handle).measure_frequency()?.value, 1_250_000.0);
    handle.close(false)?;
    script.assert_complete()?;

    // All modules share one parent resource. Opening a FormC relay selects NC;
    // it does not isolate its common terminal. No reset/open-all is implicit.
    let cases = crate::generated_cases::cases();
    let mut steps = Vec::new();
    for id in [
        "keysight.34980a|E|34937a-SwitchCloseChannel-7",
        "keysight.34980a|E|34922a-state-101-False",
    ] {
        steps.extend(
            cases
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .script
                .iter()
                .filter(|s| !matches!(s, ScriptStep::Close(_)))
                .cloned(),
        );
    }
    steps.push(ScriptStep::Close(Ok(())));
    let script = crate::trusted_script(steps);
    let factory = m::Factory::new(
        vec![m::Binding {
            endpoint: endpoint("scpi"),
            configuration: m::Configuration {
                chassis_open_all_authorized: false,
                chassis_analog_bus_open_all_authorized: false,
                clocks: vec![],
                counters: vec![],
                commissioning: m::Commissioning::NoAutonomousActionsConfirmed,
                switches: vec![
                    m::SwitchChannel {
                        channel: 7,
                        slot: 1,
                        local: 1,
                        module: m::Module::Hp34937A,
                    },
                    m::SwitchChannel {
                        channel: 101,
                        slot: 2,
                        local: 1,
                        module: m::Module::Hp34922A,
                    },
                ],
                ports: vec![m::DigitalPort {
                    port: 13,
                    slot: 3,
                    local: 104,
                    direction: m::Direction::Output,
                }],
            },
        }],
        Arc::new(script.clone()),
    )?;
    let handle = open(Arc::new(factory), "scpi")?;
    Switch(&handle).close_channel(7)?;
    assert!(!Switch(&handle).channel_is_closed(101)?);
    // DigitalIo(&handle).write_byte(13, 0)? explicitly changes the output after
    // verifying the module's commissioned byte/electrical state.
    handle.close(false)?;
    script.assert_complete()?;

    // 3585B requires qualified serial3008A00860+, R12/+30dBm50ohm/liveA/dBm.
    // MarkerPeak selects the stored trace; it does not sweep a fresh full trace.
    let script = crate::trusted_script([
        ScriptStep::Write("CF1000000HZ".into()),
        ScriptStep::Close(Ok(())),
    ]);
    let factory = a::Factory::new(
        vec![a::Binding {
            sweep_timeout: None,
            ungated_zero_span_confirmed: false,
            endpoint: endpoint("hpib"),
            commissioning: a::Commissioning::QualifiedNativeScalarConfirmed,
        }],
        Arc::new(script.clone()),
    )?;
    let handle = open(Arc::new(factory), "hpib")?;
    SpectrumAnalyzer(&handle).set_center_frequency(1_000_000.0)?;
    handle.close(false)?;
    script.assert_complete()?;
    println!("PASS compiled Agilent composition examples: five factories, shared module parent, typed views");
    Ok(())
}
