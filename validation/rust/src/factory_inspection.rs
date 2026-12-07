use instrument_api::{catalog::CatalogOperation, *};
use instrument_driver_keysight::{
    hp3497, hp34980, hp3585, hp5334, hp_radio, qualified_scpi, source332x,
};
use instrument_runtime::{DriverRegistry, Selection};
use instrument_scpi::{MessageCapabilities, ScpiFactoryInspection};
use instrument_testkit::{Script, ScriptStep};
use std::{collections::BTreeSet, sync::Arc};

fn prove<F: DriverFactory + ScpiFactoryInspection + 'static>(
    scheme: &str,
    bound: bool,
    numeric: Option<&[u32]>,
    expected: CatalogOperation,
    create: impl Fn(Endpoint, Arc<Script>) -> Result<F>,
) -> Result<()> {
    let full = MessageCapabilities {
        max_body_bytes: 12013,
        end_of_message: true,
        raw_messages: true,
        status_byte: true,
        addressed_clear: true,
        bounded_queries: true,
        exclusive_session: true,
    };
    for caps in [MessageCapabilities::default(), full] {
        let script = Arc::new(Script::new([ScriptStep::Close(Ok(()))]).with_capabilities(caps));
        let endpoint = Endpoint {
            scheme: scheme.into(),
            address: "inspection".into(),
        };
        let factory = Arc::new(create(endpoint.clone(), script.clone())?);
        let candidate = Candidate {
            endpoint,
            identity: Identity::default(),
        };
        let required = BTreeSet::new();
        let context = OpenContext {
            candidate: &candidate,
            ownership: ConnectionOwnership::Owned,
            required: &required,
        };
        let inspected = factory.inspect_operations(&context, caps)?;
        let inventory = factory.inspect_numeric_channels(&context, caps)?;
        assert_eq!(
            inventory.map(|v| v.channels().clone()),
            numeric.map(|v| v.iter().copied().collect())
        );

        let all = factory.inspect_operations(&context, full)?;
        assert!(
            all.contains(&Operation::Catalog(expected)),
            "{}",
            factory.descriptor().id
        );
        if let Some(operation) = all.difference(&inspected).next() {
            let requires_transport = BTreeSet::from([*operation]);
            let request = OpenContext {
                required: &requires_transport,
                ..context
            };
            assert_eq!(
                factory.inspect_operations(&request, caps).unwrap_err().kind,
                ErrorKind::UnsupportedOperation
            );
        }

        let unsupported =
            BTreeSet::from([Operation::Catalog(CatalogOperation::OscilloscopeAutoset)]);
        let request = OpenContext {
            required: &unsupported,
            ..context
        };
        assert_eq!(
            factory.inspect_operations(&request, caps).unwrap_err().kind,
            ErrorKind::UnsupportedOperation
        );
        assert_eq!(
            factory
                .inspect_numeric_channels(&request, caps)
                .unwrap_err()
                .kind,
            ErrorKind::UnsupportedOperation
        );

        let invalid_scheme = if scheme == "scpi" {
            "\u{a0}scpi"
        } else {
            "scpi"
        };
        let bad = Candidate {
            endpoint: Endpoint {
                scheme: invalid_scheme.into(),
                ..candidate.endpoint.clone()
            },
            ..candidate.clone()
        };
        assert_eq!(
            factory
                .inspect_operations(
                    &OpenContext {
                        candidate: &bad,
                        ..context
                    },
                    caps
                )
                .unwrap_err()
                .kind,
            ErrorKind::InvalidArgument
        );
        if bound {
            let unbound = Candidate {
                endpoint: Endpoint {
                    address: "unbound".into(),
                    ..candidate.endpoint.clone()
                },
                ..candidate.clone()
            };
            assert_eq!(
                factory
                    .inspect_operations(
                        &OpenContext {
                            candidate: &unbound,
                            ..context
                        },
                        caps
                    )
                    .unwrap_err()
                    .kind,
                ErrorKind::InvalidArgument
            );
        }

        let selection = Selection {
            driver_id: Some(factory.descriptor().id),
            ..Selection::default()
        };
        let registered: Arc<dyn DriverFactory> = factory.clone();
        let registry = DriverRegistry::new([registered])?;
        let err = registry
            .open(
                &candidate,
                &selection,
                &required,
                ExecutionMode::NativeAsync,
                ConnectionOwnership::Owned,
            )
            .err()
            .unwrap();
        assert_eq!(err.kind, ErrorKind::UnsupportedExecutionMode);
        assert_eq!(script.opens(), 0);
        let mut actual = factory.open(&context)?;
        assert_eq!(actual.operations(), inspected);
        actual.close()?;
        assert_eq!((script.opens(), script.closes()), (1, 1));
        script.assert_complete()?;
    }
    Ok(())
}

pub fn run() -> Result<()> {
    use CatalogOperation::*;
    prove(
        "hpib",
        true,
        Some(&[7]),
        DataAcquisitionMeasureVoltageDc,
        |endpoint, io| {
            hp3497::Factory::new(
                vec![hp3497::Binding {
                    endpoint,
                    configuration: hp3497::Configuration {
                        option001: true,
                        normal_dvm_routing_confirmed: true,
                        inputs: vec![hp3497::Input {
                            channel: 7,
                            slot: 0,
                            local: 0,
                            module: hp3497::Module::Option010,
                            compensation: hp3497::Compensation::None,
                        }],
                    },
                }],
                io,
            )
        },
    )?;
    prove(
        "scpi",
        true,
        Some(&[7, 101]),
        SwitchCloseChannel,
        |endpoint, io| {
            hp34980::Factory::new(
                vec![hp34980::Binding {
                    endpoint,
                    configuration: hp34980::Configuration {
                        commissioning: hp34980::Commissioning::NoAutonomousActionsConfirmed,
                        switches: vec![
                            hp34980::SwitchChannel {
                                channel: 7,
                                slot: 1,
                                local: 1,
                                module: hp34980::Module::Hp34937A,
                            },
                            hp34980::SwitchChannel {
                                channel: 101,
                                slot: 2,
                                local: 1,
                                module: hp34980::Module::Hp34922A,
                            },
                        ],
                        ports: vec![],
                        clocks: vec![],
                        counters: vec![],
                        chassis_open_all_authorized: false,
                        chassis_analog_bus_open_all_authorized: false,
                    },
                }],
                io,
            )
        },
    )?;
    prove(
        "hpib",
        true,
        None,
        SpectrumAnalyzerFetchCompletedTimeTrace,
        |endpoint, io| {
            hp3585::Factory::new(
                vec![hp3585::Binding {
                    endpoint,
                    commissioning: hp3585::Commissioning::QualifiedNativeTraceNormalModeConfirmed,
                    sweep_timeout: None,
                    ungated_zero_span_confirmed: true,
                }],
                io,
            )
        },
    )?;
    prove("hpib", false, None, CounterMeasureFrequency, |_, io| {
        hp5334::Factory::new(
            hp5334::Model::Hp5334A,
            hp5334::Commissioning::NativeInternalGatingConfirmed,
            io,
        )
    })?;
    prove(
        "hpib",
        true,
        None,
        RfSignalGeneratorConfigure,
        |endpoint, io| {
            hp_radio::Factory::new(
                hp_radio::Model::Hp8920A,
                vec![hp_radio::Binding {
                    endpoint,
                    configuration: hp_radio::Configuration {
                        model: hp_radio::Model::Hp8920A,
                        firmware: "A.18.00".into(),
                        attenuator: hp_radio::Attenuator::Electronic,
                        input_power: hp_radio::InputPower::Standard,
                        source_port: hp_radio::SourcePort::RfInOut,
                        receiver_input: hp_radio::ReceiverInput::RfInOut,
                        commissioning: hp_radio::Commissioning::Confirmed,
                    },
                }],
                io,
            )
        },
    )?;
    prove(
        "scpi",
        true,
        None,
        FunctionGeneratorReadFrequency,
        |endpoint, io| {
            qualified_scpi::Factory::for_33120a(
                vec![qualified_scpi::Binding {
                    endpoint,
                    commissioning:
                        qualified_scpi::Commissioning::ContinuousSine50OhmVppOutputChangesAuthorized,
                }],
                io,
            )
        },
    )?;
    prove(
        "scpi",
        true,
        None,
        FunctionGeneratorSetLoad,
        |endpoint, io| {
            source332x::Factory::new(
                source332x::Model::Agilent33220A,
                vec![source332x::Binding {
                    endpoint,
                    commissioning: source332x::Commissioning::NormalModeOutputProgrammingAuthorized,
                    arbitrary_option_002: false,
                }],
                io,
            )
        },
    )?;
    println!("PASS passive initial operations, numeric inventories, zero-I/O admission and registry mode refusal across seven Keysight families");
    Ok(())
}
