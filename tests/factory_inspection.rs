use instrument_api::{catalog::CatalogOperation, *};
use instrument_driver_keysight::hp3585;
use instrument_scpi::{Connector, MessageCapabilities, MessageIo, ScpiFactoryInspection};
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
struct Counted(Arc<AtomicUsize>, MessageCapabilities);
struct Port(MessageCapabilities);
impl Connector for Counted {
    fn open(&self, _: &OpenContext<'_>) -> Result<Box<dyn MessageIo>> {
        self.0.fetch_add(1, Ordering::AcqRel);
        Ok(Box::new(Port(self.1)))
    }
}
impl MessageIo for Port {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
    fn capabilities(&self) -> MessageCapabilities {
        self.0
    }
    fn write(&mut self, _: &str) -> Result<()> {
        panic!("passive inspection sent a command")
    }
    fn query(&mut self, _: &str) -> Result<String> {
        panic!("passive inspection queried a device")
    }
}
#[test]
fn trace_binding_and_declared_bound_match_actual_initial_operations_without_open() {
    let endpoint = Endpoint {
        scheme: "hpib".into(),
        address: "mock-trace".into(),
    };
    let candidate = Candidate {
        endpoint: endpoint.clone(),
        identity: Identity::default(),
    };
    let required = BTreeSet::new();
    let context = OpenContext {
        candidate: &candidate,
        ownership: ConnectionOwnership::Owned,
        required: &required,
    };
    for (ungated, bytes, expected) in [
        (false, 12013, false),
        (true, 12012, false),
        (true, 12013, true),
    ] {
        let opens = Arc::new(AtomicUsize::new(0));
        let caps = MessageCapabilities {
            max_body_bytes: bytes,
            end_of_message: true,
            raw_messages: true,
            status_byte: true,
            addressed_clear: true,
            bounded_queries: true,
            exclusive_session: true,
        };
        let factory = hp3585::Factory::new(
            vec![hp3585::Binding {
                endpoint: endpoint.clone(),
                commissioning: hp3585::Commissioning::QualifiedNativeTraceNormalModeConfirmed,
                sweep_timeout: None,
                ungated_zero_span_confirmed: ungated,
            }],
            Arc::new(Counted(opens.clone(), caps)),
        )
        .unwrap();
        let inspected = factory.inspect_operations(&context, caps).unwrap();
        assert_eq!(
            inspected.contains(&Operation::Catalog(
                CatalogOperation::SpectrumAnalyzerFetchCompletedTimeTrace
            )),
            expected
        );
        assert_eq!(opens.load(Ordering::Acquire), 0);
        let mut actual = factory.open(&context).unwrap();
        assert_eq!(inspected, actual.operations());
        assert_eq!(opens.load(Ordering::Acquire), 1);
        actual.close().unwrap();
    }
}
