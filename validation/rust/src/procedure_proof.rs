#![allow(clippy::approx_constant)] // Independent decimal bins are literal fixture data.
use instrument_api::{catalog::*, *};
use instrument_runtime::*;
use instrument_scpi::MessageCapabilities;
use instrument_testkit::*;
use std::{collections::BTreeSet, sync::Arc};
include!("../../../generated/procedure/cases.rs");
#[cfg(feature = "async")]
pub(super) enum Handle {
    Sync(DeviceHandle),
    Native(NativeDeviceHandle),
    Worker(WorkerDeviceHandle, bool),
}
#[cfg(feature = "async")]
impl Handle {
    fn operations(&self) -> &BTreeSet<Operation> {
        match self {
            Self::Sync(h) => h.operations(),
            Self::Native(h) => h.operations(),
            Self::Worker(h, _) => h.operations(),
        }
    }

    pub(super) async fn invoke(&self, r: CatalogRequest) -> Result<CatalogReply> {
        match self {
            Self::Sync(h) => h.invoke(r),
            Self::Native(h) => h.invoke_async(r).await,
            Self::Worker(h, true) => h.invoke_async(r).await,
            Self::Worker(h, false) => h.invoke(r),
        }
    }
    pub(super) async fn close(&self) -> Result<()> {
        match self {
            Self::Sync(h) => h.close(false),
            Self::Native(h) => h.close(false).await,
            Self::Worker(h, _) => h.close(false).await,
        }
    }
}
fn checkpoint(
    id: &str,
    call: usize,
) -> Option<(std::result::Result<CatalogReply, ErrorKind>, usize)> {
    let volts = |value| {
        CatalogReply::Quantity(Quantity {
            value,
            unit: Unit::Volt,
            status: MeasurementStatus::Valid,
        })
    };
    const FIXED_DC: &str = "keysight.34401a|P|fixed-dc-end-resumes-ordinary-read";
    const LONG_SWEEP: &str = "keysight.hp3585b|P|sweep-long-parked-trace";
    const POSITIVE_SPAN: &str = "keysight.hp3585b|P|positive-span-completed-time-trace-benign";
    Some(match (id, call) {
        ("keysight.34401a|Q|ratio-recognized-refuses-then-read", 0) => {
            (Err(ErrorKind::InvalidArgument), 1)
        }
        ("keysight.34401a|P|fixed-dc-clear-status-preserves-owned-polling", 2) => {
            (Err(ErrorKind::InvalidArgument), 0)
        }
        (FIXED_DC, 2) => (Ok(volts(0.0123)), 1),
        (FIXED_DC, 3) => (Ok(volts(0.0456)), 1),
        (FIXED_DC, 4) => (Ok(CatalogReply::Unit), 0),
        (LONG_SWEEP, 2) => (Ok(CatalogReply::Boolean(false)), 1),
        (LONG_SWEEP, 3) | (POSITIVE_SPAN, 2) => (Ok(CatalogReply::Boolean(true)), 3),
        (LONG_SWEEP, 4) | (POSITIVE_SPAN, 4) => (Ok(CatalogReply::Boolean(true)), 0),
        (LONG_SWEEP, 5) => (Err(ErrorKind::InvalidArgument), 1),
        (POSITIVE_SPAN, 3) => (Err(ErrorKind::InvalidArgument), 0),
        ("keysight.hp5334a|P|no-status-conditioning-refuses-then-fresh-b", 0) => {
            (Err(ErrorKind::UnsupportedOperation), 0)
        }
        ("keysight.hp5334a|P|no-status-conditioning-refuses-then-fresh-b", 1) => {
            (Ok(CatalogReply::Unit), 0)
        }
        ("keysight.hp5334b|P|no-status-conditioning-refuses-then-fresh-b", 0) => {
            (Err(ErrorKind::UnsupportedOperation), 0)
        }
        ("keysight.hp5334b|P|no-status-conditioning-refuses-then-fresh-b", 1) => {
            (Ok(CatalogReply::Unit), 0)
        }
        ("keysight.hp3585b|P|high-z-unknown-dbm-marker-refuses-then-50-ohms", 1) => {
            (Err(ErrorKind::InvalidArgument), 2)
        }
        ("keysight.hp3585b|P|high-z-unknown-dbm-marker-refuses-then-75-ohms", 1) => {
            (Err(ErrorKind::InvalidArgument), 2)
        }
        ("keysight.hp3585b|P|input-range-unknown-input-malformed-d7-quarantine-clear", 0) => {
            (Err(ErrorKind::Parse), 2)
        }
        ("keysight.hp3585b|P|input-range-unknown-input-malformed-d7-quarantine-clear", 1) => {
            (Err(ErrorKind::SessionNeedsRecovery), 0)
        }
        ("keysight.hp3585b|P|input-range-unknown-input-malformed-d7-quarantine-clear", 2) => {
            (Ok(CatalogReply::Unit), 2)
        }
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 0) => (Ok(CatalogReply::Unit), 7),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 1) => (Ok(CatalogReply::Unit), 20),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 2) => (Err(ErrorKind::Parse), 1),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 3) => {
            (Err(ErrorKind::SessionNeedsRecovery), 0)
        }
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 4) => (Ok(CatalogReply::Unit), 1),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 5) => {
            (Err(ErrorKind::InvalidArgument), 0)
        }
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 6) => {
            (Err(ErrorKind::InvalidArgument), 0)
        }
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 7) => (Ok(CatalogReply::Unit), 7),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 8) => (Ok(CatalogReply::Unit), 4),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 9) => (Ok(CatalogReply::Unit), 3),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 10) => (Ok(CatalogReply::Unit), 20),
        ("keysight.34401a|P|fixed-dc-failure-clear-requalify", 11) => (Ok(volts(-0.0256721)), 1),
        _ => return None,
    })
}

#[cfg(feature = "async")]
pub async fn run() -> Result<()> {
    let mut count = 0;
    for mode in 0..4 {
        for c in procedure_cases::cases() {
            let id = c.id.split('|').next().unwrap();
            let endpoint = Endpoint {
                scheme: if id.contains("hp5334") || id.contains("hp3585") {
                    "hpib"
                } else {
                    "scpi"
                }
                .into(),
                address: "procedure-fixture".into(),
            };
            let script = Script::new(c.script.clone()).with_capabilities(MessageCapabilities {
                max_body_bytes: 65536,
                raw_messages: !c.id.contains("no-status-conditioning-"),
                end_of_message: !c.id.contains("no-status-conditioning-"),
                status_byte: !c.id.contains("no-status-conditioning-"),
                addressed_clear: true,
                bounded_queries: true,
                exclusive_session: !c.id.contains("host-no-exclusive-capability"),
            });
            let registry = DriverRegistry::new(vec![factory(c.id, &endpoint, &script)?])?;
            let candidate = Candidate {
                endpoint,
                identity: Identity::default(),
            };
            let select = Selection {
                driver_id: Some(id.into()),
                ..Default::default()
            };
            let h = match mode {
                0 => Handle::Sync(registry.open(
                    &candidate,
                    &select,
                    &BTreeSet::new(),
                    ExecutionMode::Sync,
                    ConnectionOwnership::Owned,
                )?),
                1 => Handle::Native(
                    registry
                        .open_native(
                            &candidate,
                            &select,
                            &BTreeSet::new(),
                            ConnectionOwnership::Owned,
                        )
                        .await?,
                ),
                _ => Handle::Worker(
                    registry
                        .open_worker(
                            &candidate,
                            &select,
                            &BTreeSet::new(),
                            ConnectionOwnership::Owned,
                        )
                        .await?,
                    mode == 2,
                ),
            };
            if c.id.contains("no-status-conditioning-") {
                assert!(!h
                    .operations()
                    .contains(&Operation::Catalog(CatalogOperation::CounterConfigureInput)));
                assert!(h.operations().contains(&Operation::Catalog(
                    CatalogOperation::CounterMeasureFrequency
                )));
            }
            if c.id.contains("host-no-exclusive-capability") {
                for op in [
                    CatalogOperation::DmmBeginVoltageDcPolling,
                    CatalogOperation::DmmPollVoltageDc,
                    CatalogOperation::DmmEndVoltageDcPolling,
                ] {
                    assert!(!h.operations().contains(&Operation::Catalog(op)));
                }
            }
            for (i, r) in c.calls.iter().enumerate() {
                let check = checkpoint(c.id, i);
                let before = script.events().len();
                let actual = h.invoke(r.clone()).await;
                if i + 1 == c.calls.len()
                    && matches!(
                        c.expected_error,
                        Some(
                            ErrorKind::Parse
                                | ErrorKind::Device
                                | ErrorKind::Timeout
                                | ErrorKind::Transport
                        )
                    )
                    && !matches!(
                        r,
                        CatalogRequest::DeviceClear | CatalogRequest::AbortAndReset
                    )
                {
                    let after = script.events().len();
                    assert_eq!(
                        h.invoke(r.clone()).await.unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery,
                        "{} terminal failure follow-up mode{mode}",
                        c.id
                    );
                    assert_eq!(
                        script.events().len(),
                        after,
                        "{} replayed terminal failure",
                        c.id
                    );
                }

                if let Some((expected, exchanges)) = check {
                    assert_eq!(
                        script.events().len() - before,
                        exchanges,
                        "{} call{i} mode{mode}",
                        c.id
                    );
                    assert_eq!(
                        actual.map_err(|e| e.kind),
                        expected,
                        "{} call{i} mode{mode}",
                        c.id
                    );
                    continue;
                }
                if i + 1 == c.calls.len() {
                    if let Some(kind) = c.expected_error {
                        assert_eq!(actual.unwrap_err().kind, kind, "{} mode{mode}", c.id);
                    } else {
                        assert_eq!(
                            actual.unwrap_or_else(|e| panic!(
                                "{} mode{mode}: {e} {:?}",
                                c.id,
                                script.events()
                            )),
                            c.expected.clone().unwrap(),
                            "{} mode{mode}",
                            c.id
                        );
                    }
                } else {
                    actual.unwrap_or_else(|e| {
                        panic!("{} setup{i} mode{mode}: {e} {:?}", c.id, script.events())
                    });
                }
            }
            h.close().await?;
            script
                .assert_complete()
                .unwrap_or_else(|e| panic!("{} mode{mode}: {e} {:?}", c.id, script.events()));
            if mode >= 2 {
                script.assert_thread_affinity()?;
            }
            count += 1;
        }
    }
    println!("PASS procedure registered scenarios: {count}");
    Ok(())
}
#[cfg(not(feature = "async"))]
pub fn run_sync() -> Result<()> {
    let mut count = 0;
    for mode in 0..1 {
        for c in procedure_cases::cases() {
            let id = c.id.split('|').next().unwrap();
            let endpoint = Endpoint {
                scheme: if id.contains("hp5334") || id.contains("hp3585") {
                    "hpib"
                } else {
                    "scpi"
                }
                .into(),
                address: "procedure-fixture".into(),
            };
            let script = Script::new(c.script.clone()).with_capabilities(MessageCapabilities {
                max_body_bytes: 65536,
                raw_messages: !c.id.contains("no-status-conditioning-"),
                end_of_message: !c.id.contains("no-status-conditioning-"),
                status_byte: !c.id.contains("no-status-conditioning-"),
                addressed_clear: true,
                bounded_queries: true,
                exclusive_session: !c.id.contains("host-no-exclusive-capability"),
            });
            let registry = DriverRegistry::new(vec![factory(c.id, &endpoint, &script)?])?;
            let candidate = Candidate {
                endpoint,
                identity: Identity::default(),
            };
            let select = Selection {
                driver_id: Some(id.into()),
                ..Default::default()
            };
            let h = registry.open(
                &candidate,
                &select,
                &BTreeSet::new(),
                ExecutionMode::Sync,
                ConnectionOwnership::Owned,
            )?;
            if c.id.contains("no-status-conditioning-") {
                assert!(!h
                    .operations()
                    .contains(&Operation::Catalog(CatalogOperation::CounterConfigureInput)));
                assert!(h.operations().contains(&Operation::Catalog(
                    CatalogOperation::CounterMeasureFrequency
                )));
            }
            if c.id.contains("host-no-exclusive-capability") {
                for op in [
                    CatalogOperation::DmmBeginVoltageDcPolling,
                    CatalogOperation::DmmPollVoltageDc,
                    CatalogOperation::DmmEndVoltageDcPolling,
                ] {
                    assert!(!h.operations().contains(&Operation::Catalog(op)));
                }
            }
            for (i, r) in c.calls.iter().enumerate() {
                let check = checkpoint(c.id, i);
                let before = script.events().len();
                let actual = h.invoke(r.clone());
                if i + 1 == c.calls.len()
                    && matches!(
                        c.expected_error,
                        Some(
                            ErrorKind::Parse
                                | ErrorKind::Device
                                | ErrorKind::Timeout
                                | ErrorKind::Transport
                        )
                    )
                    && !matches!(
                        r,
                        CatalogRequest::DeviceClear | CatalogRequest::AbortAndReset
                    )
                {
                    let after = script.events().len();
                    assert_eq!(
                        h.invoke(r.clone()).unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery,
                        "{} terminal failure follow-up mode{mode}",
                        c.id
                    );
                    assert_eq!(
                        script.events().len(),
                        after,
                        "{} replayed terminal failure",
                        c.id
                    );
                }

                if let Some((expected, exchanges)) = check {
                    assert_eq!(
                        script.events().len() - before,
                        exchanges,
                        "{} call{i} mode{mode}",
                        c.id
                    );
                    assert_eq!(
                        actual.map_err(|e| e.kind),
                        expected,
                        "{} call{i} mode{mode}",
                        c.id
                    );
                    continue;
                }
                if i + 1 == c.calls.len() {
                    if let Some(kind) = c.expected_error {
                        assert_eq!(actual.unwrap_err().kind, kind, "{} mode{mode}", c.id);
                    } else {
                        assert_eq!(
                            actual.unwrap_or_else(|e| panic!(
                                "{} mode{mode}: {e} {:?}",
                                c.id,
                                script.events()
                            )),
                            c.expected.clone().unwrap(),
                            "{} mode{mode}",
                            c.id
                        );
                    }
                } else {
                    actual.unwrap_or_else(|e| {
                        panic!("{} setup{i} mode{mode}: {e} {:?}", c.id, script.events())
                    });
                }
            }
            h.close(false)?;
            script
                .assert_complete()
                .unwrap_or_else(|e| panic!("{} mode{mode}: {e} {:?}", c.id, script.events()));
            if mode >= 2 {
                script.assert_thread_affinity()?;
            }
            count += 1;
        }
    }
    println!("PASS default-feature procedure registered scenarios: {count}");
    Ok(())
}
fn factory(case: &str, endpoint: &Endpoint, script: &Script) -> Result<Arc<dyn DriverFactory>> {
    use instrument_driver_keysight::{
        hp34980 as switch, hp3585 as analyzer, hp5334 as counter, qualified_scpi as q,
    };
    let host = Arc::new(script.clone());
    let id = case.split('|').next().unwrap();
    Ok(match id {
        "keysight.34401a" | "keysight.53132a" => Arc::new({
            let factory = q::Factory::new(
                if id == "keysight.34401a" {
                    q::Model::Agilent34401A
                } else {
                    q::Model::Agilent53132A
                },
                vec![q::Binding {
                    endpoint: endpoint.clone(),
                    commissioning: if id == "keysight.34401a" {
                        q::Commissioning::GpibScpiRevision2Confirmed
                    } else {
                        q::Commissioning::GpibScpiConfirmed
                    },
                }],
                host.clone(),
            )?;
            #[cfg(feature = "async")]
            let factory = factory.with_native_connector(host);
            factory
        }),
        "keysight.hp5334a" | "keysight.hp5334b" => Arc::new({
            let factory = counter::Factory::new(
                if id.ends_with('a') {
                    counter::Model::Hp5334A
                } else {
                    counter::Model::Hp5334B
                },
                counter::Commissioning::NativeInternalGatingConfirmed,
                host.clone(),
            )?;
            #[cfg(feature = "async")]
            let factory = factory.with_native_connector(host);
            factory
        }),
        "keysight.hp3585b" => Arc::new({
            let factory = analyzer::Factory::new(
                vec![analyzer::Binding {
                    endpoint: endpoint.clone(),
                    commissioning: analyzer::Commissioning::QualifiedNativeTraceNormalModeConfirmed,
                    sweep_timeout: Some(std::time::Duration::from_secs(180)),
                    ungated_zero_span_confirmed: !case.contains("flag-disabled"),
                }],
                host.clone(),
            )?
            .with_sweep_timeout(std::time::Duration::from_secs(90))?;
            #[cfg(feature = "async")]
            let factory = factory.with_native_connector(host);
            factory
        }),
        "keysight.34980a" => {
            let relay = case.contains("34937a") || case.contains("no-eligible-mux");
            let digital = case.contains("34950a");
            let switches = if digital {
                vec![]
            } else if relay {
                [(401, 28), (402, 29), (403, 32)]
                    .into_iter()
                    .map(|(channel, local)| switch::SwitchChannel {
                        channel,
                        slot: 8,
                        local,
                        module: switch::Module::Hp34937A,
                    })
                    .collect()
            } else {
                [
                    (17, 70),
                    (230000, 924),
                    (8070, 911),
                    (47, 36),
                    (48, 35),
                    (51, 914),
                    (52, 921),
                ]
                .into_iter()
                .map(|(channel, local)| switch::SwitchChannel {
                    channel,
                    slot: 8,
                    local,
                    module: switch::Module::Hp34922A,
                })
                .collect()
            };
            Arc::new({
                let factory = switch::Factory::new(
                    vec![switch::Binding {
                        endpoint: endpoint.clone(),
                        configuration: switch::Configuration {
                            commissioning: switch::Commissioning::NoAutonomousActionsConfirmed,
                            switches,
                            ports: vec![],
                            clocks: if digital {
                                vec![switch::ClockModule {
                                    module: 510000,
                                    slot: 8,
                                }]
                            } else {
                                vec![]
                            },
                            counters: if digital {
                                vec![switch::CounterChannel {
                                    channel: 501,
                                    slot: 8,
                                    local: 302,
                                }]
                            } else {
                                vec![]
                            },
                            chassis_open_all_authorized: case.contains("flag-disabled")
                                || case.contains("no-eligible-mux"),
                            chassis_analog_bus_open_all_authorized: case.contains("abus-")
                                && !case.contains("flag-disabled"),
                        },
                    }],
                    host.clone(),
                )?;
                #[cfg(feature = "async")]
                let factory = factory.with_native_connector(host);
                factory
            })
        }
        _ => panic!("unknown procedure fixture {id}"),
    })
}
