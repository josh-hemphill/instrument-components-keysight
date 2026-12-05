//! Existing independent manual tape as a focused state-regression discriminator.
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::hp3585 as hp;
use instrument_runtime::*;
use instrument_scpi::MessageCapabilities;
use instrument_testkit::Script;
use std::{collections::BTreeSet, sync::Arc};
include!("../generated/extended/cases.rs");

#[test]
fn disabled_tracking_intent_cannot_be_resurrected() -> Result<()> {
    let case = extended_cases::cases()
        .into_iter()
        .find(|c| c.id == "keysight.hp3585b|X|tracking-reenable-known-intent")
        .unwrap();
    let endpoint = Endpoint {
        scheme: "hpib".into(),
        address: "retirement-proof".into(),
    };
    let script = Script::new(case.script.clone()).with_capabilities(MessageCapabilities {
        max_body_bytes: 65536,
        end_of_message: true,
        raw_messages: true,
        status_byte: true,
        addressed_clear: true,
        bounded_queries: true,
        exclusive_session: true,
    });
    let factory = hp::Factory::new(
        vec![hp::Binding {
            endpoint: endpoint.clone(),
            commissioning: hp::Commissioning::QualifiedNativeTraceNormalModeConfirmed,
            sweep_timeout: None,
            ungated_zero_span_confirmed: false,
        }],
        Arc::new(script.clone()),
    )?;
    let registry = DriverRegistry::new(vec![Arc::new(factory) as Arc<dyn DriverFactory>])?;
    let handle = registry.open(
        &Candidate {
            endpoint,
            identity: Identity::default(),
        },
        &Selection {
            driver_id: Some("keysight.hp3585b".into()),
            ..Default::default()
        },
        &BTreeSet::new(),
        ExecutionMode::Sync,
        ConnectionOwnership::Owned,
    )?;
    handle.invoke(case.calls[0].clone())?;
    handle.invoke(case.calls[1].clone())?;
    let before = script.events().len();
    assert_eq!(
        handle.invoke(case.calls[2].clone()).unwrap_err().kind,
        ErrorKind::InvalidArgument,
        "retired offset must refuse before a new transfer"
    );
    assert_eq!(
        script.events().len(),
        before,
        "retired offset refusal must have no I/O"
    );
    handle.close(false)?;
    script.assert_complete()?;
    println!("PASS tracking retirement refuses re-enable without I/O");
    Ok(())
}
