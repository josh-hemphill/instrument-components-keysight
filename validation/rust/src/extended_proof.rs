use instrument_api::{catalog::*, *};
use instrument_runtime::*;
use instrument_scpi::MessageCapabilities;
use instrument_testkit::*;
use std::{collections::BTreeSet, sync::Arc};
include!("../../../generated/extended/cases.rs");
include!("../../../generated/gaps/cases.rs");
fn caps() -> MessageCapabilities {
    MessageCapabilities {
        max_body_bytes: 65536,
        end_of_message: true,
        raw_messages: true,
        status_byte: true,
        addressed_clear: true,
        bounded_queries: true,
        exclusive_session: true,
    }
}
fn compare(actual: Result<CatalogReply>, case: &CatalogCase, last: bool) {
    if !last {
        actual.unwrap_or_else(|e| panic!("{} setup: {e:?}", case.id));
        return;
    }
    if let Some(kind) = case.expected_error {
        assert_eq!(actual.unwrap_err().kind, kind, "{}", case.id);
    } else {
        assert_eq!(
            actual.unwrap_or_else(|e| panic!("{} expected success: {e:?}", case.id)),
            case.expected.clone().unwrap(),
            "{}",
            case.id
        );
    }
}
#[path = "gap_proof.rs"]
mod gap_proof;
pub async fn run() -> Result<()> {
    gap_proof::run().await?;
    gap_proof::read_only_guard_health().await?;
    passive_source_registration()?;
    address_admission()?;
    readonly_refusal_health().await?;
    let mut verified = 0usize;
    let mut faults = 0usize;
    for mode in 0..4 {
        for (case, injected) in proof_cases() {
            let id = case.id.split('|').next().unwrap();
            let endpoint = Endpoint {
                scheme: if id.contains("hp3585") {
                    "hpib"
                } else {
                    "scpi"
                }
                .into(),
                address: "manual-fixture".into(),
            };
            let script = Script::new(case.script.clone()).with_capabilities(caps());
            let factory = factory(id, &endpoint, &script)?;
            let registry = DriverRegistry::new(vec![factory])?;
            let candidate = Candidate {
                endpoint,
                identity: Identity::default(),
            };
            let selection = Selection {
                driver_id: Some(id.into()),
                ..Default::default()
            };
            let mut observed_failure = false;
            if mode == 0 {
                let handle = registry.open(
                    &candidate,
                    &selection,
                    &BTreeSet::new(),
                    ExecutionMode::Sync,
                    ConnectionOwnership::Owned,
                )?;
                for (i, r) in case.calls.iter().enumerate() {
                    let value = handle.invoke(r.clone());
                    if let (true, Err(error)) = (injected, &value) {
                        assert_eq!(error.kind, ErrorKind::Timeout, "{}", case.id);
                        observed_failure = true;
                        break;
                    }
                    compare(value, &case, i + 1 == case.calls.len());
                }
                handle.close(false)?;
            } else if mode == 1 {
                let handle = registry
                    .open_native(
                        &candidate,
                        &selection,
                        &BTreeSet::new(),
                        ConnectionOwnership::Owned,
                    )
                    .await?;
                for (i, r) in case.calls.iter().enumerate() {
                    let value = handle.invoke_async(r.clone()).await;
                    if let (true, Err(error)) = (injected, &value) {
                        assert_eq!(error.kind, ErrorKind::Timeout, "{}", case.id);
                        observed_failure = true;
                        break;
                    }
                    compare(value, &case, i + 1 == case.calls.len());
                }
                handle.close(false).await?;
            } else {
                let handle = registry
                    .open_worker(
                        &candidate,
                        &selection,
                        &BTreeSet::new(),
                        ConnectionOwnership::Owned,
                    )
                    .await?;
                for (i, r) in case.calls.iter().enumerate() {
                    let value = if mode == 2 {
                        handle.invoke_async(r.clone()).await
                    } else {
                        handle.invoke(r.clone())
                    };
                    if let (true, Err(error)) = (injected, &value) {
                        assert_eq!(error.kind, ErrorKind::Timeout, "{}", case.id);
                        observed_failure = true;
                        break;
                    }
                    compare(value, &case, i + 1 == case.calls.len());
                }
                handle.close(false).await?;
                script.assert_thread_affinity()?;
            }
            assert!(
                !injected || observed_failure,
                "{} failed to observe injected timeout",
                case.id
            );
            script
                .assert_complete()
                .unwrap_or_else(|e| panic!("{} mode{mode}: {e} {:?}", case.id, script.events()));
            verified += 1;
            if injected {
                faults += 1;
            }
        }
    }
    println!("PASS extended registered scenarios: {verified}, injected timeouts: {faults}");
    Ok(())
}
fn factory(id: &str, endpoint: &Endpoint, script: &Script) -> Result<Arc<dyn DriverFactory>> {
    use instrument_driver_keysight::{hp34980 as mainframe, hp3585 as hp, source332x as source};
    let host = Arc::new(script.clone());
    Ok(if id == "keysight.34401a" || id == "keysight.53132a" {
        use instrument_driver_keysight::qualified_scpi as q;
        Arc::new(
            q::Factory::new(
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
            )?
            .with_native_connector(host),
        )
    } else if id == "keysight.hp3585b" {
        Arc::new(
            hp::Factory::new(
                vec![hp::Binding {
                    endpoint: endpoint.clone(),
                    commissioning: hp::Commissioning::QualifiedNativeTraceNormalModeConfirmed,
                    sweep_timeout: None,
                    ungated_zero_span_confirmed: false,
                }],
                host.clone(),
            )?
            .with_native_connector(host),
        )
    } else if id == "keysight.34980a" {
        let mut switches = (1..=65)
            .map(|local| mainframe::SwitchChannel {
                channel: 8000 + u32::from(local),
                slot: 8,
                local,
                module: mainframe::Module::Hp34922A,
            })
            .collect::<Vec<_>>();
        for local in [911, 924] {
            switches.push(mainframe::SwitchChannel {
                channel: 8000 + u32::from(local),
                slot: 8,
                local,
                module: mainframe::Module::Hp34922A,
            });
        }
        switches.extend((1..=32).map(|local| mainframe::SwitchChannel {
            channel: 7000 + u32::from(local),
            slot: 7,
            local,
            module: mainframe::Module::Hp34937A,
        }));
        Arc::new(
            mainframe::Factory::new(
                vec![mainframe::Binding {
                    endpoint: endpoint.clone(),
                    configuration: mainframe::Configuration {
                        commissioning: mainframe::Commissioning::NoAutonomousActionsConfirmed,
                        switches,
                        ports: vec![],
                        clocks: vec![mainframe::ClockModule { module: 3, slot: 3 }],
                        counters: vec![mainframe::CounterChannel {
                            channel: 3301,
                            slot: 3,
                            local: 301,
                        }],
                        chassis_open_all_authorized: true,
                        chassis_analog_bus_open_all_authorized: false,
                    },
                }],
                host.clone(),
            )?
            .with_native_connector(host),
        )
    } else {
        Arc::new(
            source::Factory::new(
                if id == "keysight.33210a" {
                    source::Model::Agilent33210A
                } else {
                    source::Model::Agilent33220A
                },
                vec![source::Binding {
                    endpoint: endpoint.clone(),
                    commissioning: source::Commissioning::NormalModeOutputProgrammingAuthorized,
                    arbitrary_option_002: false,
                }],
                host.clone(),
            )?
            .with_native_connector(host),
        )
    })
}

fn proof_cases() -> impl Iterator<Item = (CatalogCase, bool)> {
    extended_cases::cases()
        .into_iter()
        .chain(gap_cases::cases())
        .flat_map(|case| {
            let count = if case.expected_error.is_none() {
                case.script.len().saturating_sub(1)
            } else {
                0
            };
            std::iter::once((case.clone(), false)).chain((0..count).filter_map(move |index| {
                let failure = DriverError::new(ErrorKind::Timeout, "Injected exchange deadline");
                let step = match &case.script[index] {
                    ScriptStep::Write(m) => ScriptStep::WriteFailure(m.clone(), failure),
                    ScriptStep::Query(m, _) => ScriptStep::Query(m.clone(), Err(failure)),
                    ScriptStep::QueryBytes(m, n, _) => {
                        ScriptStep::QueryBytes(m.clone(), *n, Err(failure))
                    }
                    ScriptStep::Status(_) => ScriptStep::Status(Err(failure)),
                    ScriptStep::DeviceClear(_) => ScriptStep::DeviceClear(Err(failure)),
                    _ => return None,
                };
                let mut changed = case.clone();
                changed.script.truncate(index);
                changed.script.push(step);
                changed.script.push(ScriptStep::Close(Ok(())));
                Some((changed, true))
            }))
        })
}

fn passive_source_registration() -> Result<()> {
    use instrument_driver_keysight::{compose_factories, source332x as source, sync_factories};
    let script = Script::new([]);
    let endpoint = Endpoint {
        scheme: "scpi".into(),
        address: "manual-fixture".into(),
    };
    let mut replacements: Vec<Arc<dyn DriverFactory>> = Vec::new();
    for model in [source::Model::Agilent33210A, source::Model::Agilent33220A] {
        replacements.push(Arc::new(source::Factory::new(
            model,
            vec![source::Binding {
                endpoint: endpoint.clone(),
                commissioning: source::Commissioning::NormalModeOutputProgrammingAuthorized,
                arbitrary_option_002: false,
            }],
            Arc::new(script.clone()),
        )?));
    }
    assert_eq!(
        compose_factories(
            Vec::new(),
            vec![replacements[0].clone(), replacements[0].clone()]
        )
        .err()
        .unwrap()
        .kind,
        ErrorKind::DriverContractViolation
    );
    let registry = DriverRegistry::new(compose_factories(
        sync_factories(Arc::new(script.clone()), &Default::default())?,
        replacements,
    )?)?;
    for model in ["33210a", "33220A"] {
        for maker in [
            "AGILENT TECHNOLOGIES",
            "Agilent",
            "keysight technologies",
            "KEYSIGHT",
        ] {
            let candidate = Candidate {
                endpoint: endpoint.clone(),
                identity: Identity {
                    manufacturer: Some(maker.into()),
                    model: Some(model.into()),
                    ..Default::default()
                },
            };
            assert_eq!(
                registry
                    .select(&candidate, &Selection::default())?
                    .driver_id,
                format!("keysight.{}", model.to_ascii_lowercase())
            );
        }
    }
    assert_eq!(script.opens(), 0);
    script.assert_complete()?;
    Ok(())
}

fn address_admission() -> Result<()> {
    use instrument_driver_keysight::hp34980 as h;
    let script = Script::new([]);
    let endpoint = Endpoint {
        scheme: "scpi".into(),
        address: "address-admission".into(),
    };
    for slot in 1..=8 {
        let local = h::ChannelAddress::from_slot_notation(slot, "s911")?;
        assert_eq!(
            local,
            h::ChannelAddress::from_native(u32::from(slot) * 1000 + 911)?
        );
        assert_eq!(local.slot(), slot);
        assert_eq!(local.local(), 911);
        assert_eq!(local.native(), u32::from(slot) * 1000 + 911);
    }
    for value in [0, 999, 1000, 9000, u32::MAX] {
        assert_eq!(
            h::ChannelAddress::from_native(value).unwrap_err().kind,
            ErrorKind::InvalidArgument
        );
    }
    for value in [
        "",
        "s",
        "s0",
        "s1000",
        "s-1",
        "s911;*RST",
        "s91１",
        " s911",
        "s911 ",
    ] {
        assert_eq!(
            h::ChannelAddress::from_slot_notation(8, value)
                .unwrap_err()
                .kind,
            ErrorKind::InvalidArgument
        );
    }
    for slot in [0, 9, 255] {
        assert_eq!(
            h::ChannelAddress::new(slot, 911).unwrap_err().kind,
            ErrorKind::InvalidArgument
        );
    }
    let physical = h::ChannelAddress::from_native(8911)?;
    let config = h::Configuration {
        commissioning: h::Commissioning::NoAutonomousActionsConfirmed,
        switches: vec![
            physical.switch(h::Module::Hp34922A, Some(1)),
            physical.switch(h::Module::Hp34922A, Some(2)),
        ],
        ports: vec![],
        clocks: vec![],
        counters: vec![],
        chassis_open_all_authorized: false,
        chassis_analog_bus_open_all_authorized: false,
    };
    assert_eq!(
        h::Factory::new(
            vec![h::Binding {
                endpoint,
                configuration: config
            }],
            Arc::new(script.clone())
        )
        .err()
        .unwrap()
        .kind,
        ErrorKind::InvalidArgument
    );
    assert_eq!(script.opens(), 0);
    script.assert_complete()?;
    Ok(())
}

async fn readonly_refusal_health() -> Result<()> {
    for case in extended_cases::cases().into_iter().filter(|c| {
        c.id.contains("|X|guard-")
            || (c.id.contains("|X|load-") && c.expected_error.is_some())
            || c.id.ends_with("pulse-frequency-edge-drift")
            || c.id.ends_with("burst-immediate-infinite-rejected")
            || c.id.ends_with("burst-gated-source-reject-IMM")
            || c.id.ends_with("manual-point-out-of-span")
    }) {
        for mode in 0..4 {
            let id = case.id.split('|').next().unwrap();
            let model = if id == "keysight.33210a" {
                "33210A"
            } else {
                "33220A"
            };
            let expected = case.expected_error.unwrap();
            let dirty = matches!(expected, ErrorKind::Parse | ErrorKind::Device);
            let hp = id == "keysight.hp3585b";
            let mut steps = case.script.clone();
            steps.pop();
            if dirty {
                steps.push(ScriptStep::DeviceClear(Ok(())));
            }
            let followup = if hp {
                let success = extended_cases::cases()
                    .into_iter()
                    .find(|c| c.id == "keysight.hp3585b|X|manual-point")
                    .unwrap();
                steps.extend(
                    success
                        .script
                        .into_iter()
                        .filter(|step| !matches!(step, ScriptStep::Close(_))),
                );
                success.calls[0].clone()
            } else {
                steps.push(ScriptStep::Query(
                    "*IDN?".into(),
                    Ok(format!("Agilent Technologies,{model},SN,1")),
                ));
                CatalogRequest::QueryIdentity
            };
            steps.push(ScriptStep::Close(Ok(())));
            let script = Script::new(steps).with_capabilities(caps());
            let endpoint = Endpoint {
                scheme: if hp { "hpib" } else { "scpi" }.into(),
                address: "manual-fixture".into(),
            };
            let registry = DriverRegistry::new(vec![factory(id, &endpoint, &script)?])?;
            let candidate = Candidate {
                endpoint,
                identity: Default::default(),
            };
            let selection = Selection {
                driver_id: Some(id.into()),
                ..Default::default()
            };
            let request = case.calls[0].clone();
            if mode == 0 {
                let h = registry.open(
                    &candidate,
                    &selection,
                    &BTreeSet::new(),
                    ExecutionMode::Sync,
                    ConnectionOwnership::Owned,
                )?;
                assert_eq!(h.invoke(request).unwrap_err().kind, expected);
                if dirty {
                    assert_eq!(
                        h.invoke(followup.clone()).unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery
                    );
                    h.invoke(CatalogRequest::DeviceClear)?;
                }
                h.invoke(followup.clone())?;
                h.close(false)?;
            } else if mode == 1 {
                let h = registry
                    .open_native(
                        &candidate,
                        &selection,
                        &BTreeSet::new(),
                        ConnectionOwnership::Owned,
                    )
                    .await?;
                assert_eq!(h.invoke_async(request).await.unwrap_err().kind, expected);
                if dirty {
                    assert_eq!(
                        h.invoke_async(followup.clone()).await.unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery
                    );
                    h.invoke_async(CatalogRequest::DeviceClear).await?;
                }
                h.invoke_async(followup.clone()).await?;
                h.close(false).await?;
            } else {
                let h = registry
                    .open_worker(
                        &candidate,
                        &selection,
                        &BTreeSet::new(),
                        ConnectionOwnership::Owned,
                    )
                    .await?;
                if mode == 2 {
                    assert_eq!(h.invoke_async(request).await.unwrap_err().kind, expected);
                    if dirty {
                        assert_eq!(
                            h.invoke_async(followup.clone()).await.unwrap_err().kind,
                            ErrorKind::SessionNeedsRecovery
                        );
                        h.invoke_async(CatalogRequest::DeviceClear).await?;
                    }
                    h.invoke_async(followup.clone()).await?;
                } else {
                    assert_eq!(h.invoke(request).unwrap_err().kind, expected);
                    if dirty {
                        assert_eq!(
                            h.invoke(followup.clone()).unwrap_err().kind,
                            ErrorKind::SessionNeedsRecovery
                        );
                        h.invoke(CatalogRequest::DeviceClear)?;
                    }
                    h.invoke(followup.clone())?;
                }
                h.close(false).await?;
                script.assert_thread_affinity()?;
            }
            script.assert_complete()?;
            assert_eq!(script.opens(), 1);
            assert_eq!(script.closes(), 1);
        }
    }
    Ok(())
}
