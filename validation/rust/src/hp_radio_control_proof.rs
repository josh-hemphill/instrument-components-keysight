//! Actual RF factories preserve qualified output intent until the first mutation.
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::hp_radio as rf;
use instrument_runtime::*;
use instrument_scpi::*;
use instrument_testkit::*;
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};
#[derive(Clone, Default)]
struct Control {
    armed: Arc<AtomicBool>,
    flag: instrument_api::cancellation::CancellationFlag,
    complete: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
}
struct Scope {
    _scope: Option<instrument_api::cancellation::Scope>,
}
impl InvocationScope for Scope {}
struct Context(Control);
impl TransactionContext for Context {
    fn enter(&self) -> Box<dyn InvocationScope> {
        let scope = if self.0.armed.swap(false, Ordering::SeqCst) {
            self.0.flag.cancel();
            Some(self.0.flag.enter())
        } else {
            None
        };
        Box::new(Scope { _scope: scope })
    }
}
struct Lease(Control);
impl TransactionLease for Lease {
    fn complete(&mut self) -> Result<()> {
        self.0.complete.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn fail(&mut self) {
        self.0.failed.store(true, Ordering::SeqCst);
    }
    fn context(&self) -> Option<Arc<dyn TransactionContext>> {
        Some(Arc::new(Context(self.0.clone())))
    }
}
#[derive(Clone)]
struct Host {
    script: Script,
    control: Control,
}
struct Io {
    inner: Box<dyn MessageIo>,
    control: Control,
}
impl Connector for Host {
    fn open(&self, c: &OpenContext<'_>) -> Result<Box<dyn MessageIo>> {
        Ok(Box::new(Io {
            inner: Connector::open(&self.script, c)?,
            control: self.control.clone(),
        }))
    }
}
impl MessageIo for Io {
    fn capabilities(&self) -> MessageCapabilities {
        self.inner.capabilities()
    }
    fn begin_transaction(&mut self, _: bool) -> Result<Option<Box<dyn TransactionLease>>> {
        Ok(Some(Box::new(Lease(self.control.clone()))))
    }
    fn write(&mut self, m: &str) -> Result<()> {
        self.inner.write(m)
    }
    fn query(&mut self, m: &str) -> Result<String> {
        self.inner.query(m)
    }
    fn query_bounded(&mut self, m: &str, n: usize) -> Result<String> {
        self.inner.query_bounded(m, n)
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
#[cfg(feature = "async")]
struct Native {
    inner: Box<dyn AsyncMessageIo>,
    control: Control,
}
#[cfg(feature = "async")]
impl AsyncConnector for Host {
    fn open<'a>(&'a self, c: &'a OpenContext<'_>) -> DriverFuture<'a, Box<dyn AsyncMessageIo>> {
        Box::pin(async move {
            Ok(Box::new(Native {
                inner: AsyncConnector::open(&self.script, c).await?,
                control: self.control.clone(),
            }) as Box<dyn AsyncMessageIo>)
        })
    }
}
#[cfg(feature = "async")]
impl AsyncMessageIo for Native {
    fn capabilities(&self) -> MessageCapabilities {
        self.inner.capabilities()
    }
    fn begin_transaction<'a>(
        &'a mut self,
        _: bool,
    ) -> DriverFuture<'a, Option<Box<dyn TransactionLease>>> {
        Box::pin(async move {
            Ok(Some(
                Box::new(Lease(self.control.clone())) as Box<dyn TransactionLease>
            ))
        })
    }
    fn write<'a>(&'a mut self, m: &'a str) -> DriverFuture<'a, ()> {
        self.inner.write(m)
    }
    fn query<'a>(&'a mut self, m: &'a str) -> DriverFuture<'a, String> {
        self.inner.query(m)
    }
    fn query_bounded<'a>(&'a mut self, m: &'a str, n: usize) -> DriverFuture<'a, String> {
        self.inner.query_bounded(m, n)
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
fn setup(
    index: usize,
) -> Result<(
    DriverRegistry,
    Script,
    Control,
    Candidate,
    Selection,
    CatalogCase,
)> {
    let (model, id, firmware) = [
        (rf::Model::Hp8920A, "keysight.hp8920a", "A.18.00"),
        (rf::Model::Hp8920B, "keysight.hp8920b", "B.06.00"),
        (rf::Model::Hp8921A, "keysight.hp8921a", "A.15.00"),
    ][index];
    let original = crate::generated_cases::cases()
        .into_iter()
        .find(|c| c.id == format!("{id}|R:E:Standard:RfInOut:RfInOut|configure-enable-state-true"))
        .unwrap();
    let script = Script::new(original.script.clone()).with_capabilities(MessageCapabilities {
        max_body_bytes: 256,
        bounded_queries: true,
        exclusive_session: true,
        ..Default::default()
    });
    let control = Control::default();
    let host = Arc::new(Host {
        script: script.clone(),
        control: control.clone(),
    });
    let endpoint = Endpoint {
        scheme: "hpib".into(),
        address: "radio-local-cancel".into(),
    };
    let factory = rf::Factory::new(
        model,
        vec![rf::Binding {
            endpoint: endpoint.clone(),
            configuration: rf::Configuration {
                model,
                firmware: firmware.into(),
                attenuator: rf::Attenuator::Electronic,
                input_power: rf::InputPower::Standard,
                source_port: rf::SourcePort::RfInOut,
                receiver_input: rf::ReceiverInput::RfInOut,
                commissioning: rf::Commissioning::Confirmed,
            },
        }],
        host.clone(),
    )?;
    #[cfg(feature = "async")]
    let factory = factory.with_native_connector(host);
    Ok((
        DriverRegistry::new(vec![Arc::new(factory) as Arc<dyn DriverFactory>])?,
        script,
        control,
        Candidate {
            endpoint,
            identity: Identity::default(),
        },
        Selection {
            driver_id: Some(id.into()),
            ..Default::default()
        },
        original,
    ))
}
pub fn synchronous() -> Result<()> {
    for index in 0..3 {
        let (registry, script, control, candidate, select, original) = setup(index)?;
        let h = registry.open(
            &candidate,
            &select,
            &BTreeSet::new(),
            ExecutionMode::Sync,
            ConnectionOwnership::Owned,
        )?;
        h.invoke(original.calls[0].clone())?;
        let before = script.events().len();
        let complete = control.complete.load(Ordering::SeqCst);
        control.armed.store(true, Ordering::SeqCst);
        assert_eq!(
            h.invoke(CatalogRequest::RfSignalGeneratorOutputStateQuery)
                .unwrap_err()
                .kind,
            ErrorKind::CancelledBeforeDispatch
        );
        assert_eq!(script.events().len(), before);
        assert_eq!(control.complete.load(Ordering::SeqCst), complete);
        assert!(!control.failed.load(Ordering::SeqCst));
        h.invoke(original.calls[1].clone())?;
        assert_eq!(
            h.invoke(original.calls[2].clone())?,
            original.expected.unwrap()
        );
        h.close(false)?;
        script.assert_complete()?;
    }
    println!(
        "PASS HP8920A/B/8921A configured intent survives untouched cancellation:3 sync scenarios"
    );
    Ok(())
}
#[cfg(feature = "async")]
pub async fn asynchronous() -> Result<()> {
    use crate::procedure_proof::Handle;
    for mode in 0..4 {
        for index in 0..3 {
            let (registry, script, control, candidate, select, original) = setup(index)?;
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
            h.invoke(original.calls[0].clone()).await?;
            let before = script.events().len();
            let complete = control.complete.load(Ordering::SeqCst);
            control.armed.store(true, Ordering::SeqCst);
            assert_eq!(
                h.invoke(CatalogRequest::RfSignalGeneratorOutputStateQuery)
                    .await
                    .unwrap_err()
                    .kind,
                ErrorKind::CancelledBeforeDispatch
            );
            assert_eq!(script.events().len(), before);
            assert_eq!(control.complete.load(Ordering::SeqCst), complete);
            assert!(!control.failed.load(Ordering::SeqCst));
            h.invoke(original.calls[1].clone()).await?;
            assert_eq!(
                h.invoke(original.calls[2].clone()).await?,
                original.expected.unwrap()
            );
            h.close().await?;
            script.assert_complete()?;
            if mode >= 2 {
                script.assert_thread_affinity()?;
            }
        }
    }
    println!("PASS HP8920A/B/8921A configured intent survives untouched cancellation:12 frontend scenarios");
    Ok(())
}
