//! Real pending host IO behind the actual new factories; no device progress or hardware.
use crate::{generated_cases, qualified_fixture};
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::source332x;
use instrument_runtime::*;
use instrument_scpi::*;
use instrument_testkit::*;
use std::{
    collections::BTreeSet,
    future::Future,
    pin::Pin,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    task::{Context, Poll, Waker},
};

const SCOPES: [(&str, Option<&str>); 10] = [
    ("keysight.34401a|E|VoltageDc-auto", None),
    (
        "keysight.33120a|E|read-frequency",
        Some("keysight.33120a|E|frequency-1000"),
    ),
    (
        "keysight.53132a|E|Frequency-channel-1",
        Some("keysight.53132a|E|Frequency-channel-1"),
    ),
    (
        "keysight.hp3585b|E|marker-X-ordinary",
        Some("keysight.hp3585b|E|marker-X-ordinary"),
    ),
    (
        "keysight.34980a|E|34937a-state-7-False",
        Some("keysight.34980a|E|34937a-SwitchCloseChannel-7"),
    ),
    (
        "keysight.34980a|E|34922a-state-101-False",
        Some("keysight.34980a|E|34922a-SwitchCloseChannel-101"),
    ),
    (
        "keysight.34980a|E|34950a-read-7-0",
        Some("keysight.34980a|E|34950a-write-13-0"),
    ),
    (
        "keysight.34980a|E|34950a-read-29-0",
        Some("keysight.34980a|E|34950a-write-61-0"),
    ),
    (
        "keysight.33210a|X|load-high-impedance",
        Some("keysight.33210a|X|load-high-impedance"),
    ),
    (
        "keysight.33220a|X|load-high-impedance",
        Some("keysight.33220a|X|load-high-impedance"),
    ),
];
fn cases() -> std::collections::BTreeMap<&'static str, CatalogCase> {
    generated_cases::cases()
        .into_iter()
        .chain(crate::extended_proof::extended_cases::cases())
        .map(|c| (c.id, c))
        .collect()
}
fn candidate(id: &str) -> Candidate {
    Candidate {
        endpoint: Endpoint {
            scheme: if id.starts_with("keysight.hp") {
                "hpib"
            } else {
                "scpi"
            }
            .into(),
            address: "fixture".into(),
        },
        identity: Identity::default(),
    }
}
fn selection(id: &str) -> Selection {
    Selection {
        driver_id: Some(id.split('|').next().unwrap().into()),
        ..Selection::default()
    }
}
fn factory(id: &str, host: &Host) -> Result<Arc<dyn DriverFactory>> {
    if let Some(factory) = qualified_fixture::factory(id, host, true)? {
        return Ok(factory);
    }
    let model = match id.split('|').next() {
        Some("keysight.33210a") => source332x::Model::Agilent33210A,
        Some("keysight.33220a") => source332x::Model::Agilent33220A,
        _ => panic!("Missing pending-operation factory {id}"),
    };
    let host = Arc::new(host.clone());
    Ok(Arc::new(
        source332x::Factory::new(
            model,
            vec![source332x::Binding {
                endpoint: candidate(id).endpoint,
                commissioning: source332x::Commissioning::NormalModeOutputProgrammingAuthorized,
                arbitrary_option_002: false,
            }],
            host.clone(),
        )?
        .with_native_connector(host),
    ))
}
#[derive(Clone)]
struct Host {
    expiry: crate::controlled_deadline::ControlledDeadline,
    script: Script,
    pending_at: usize,
    pending_message: String,
    pending_write: bool,
    response: String,
    deadline: bool,
    native_only: bool,
    calls: Arc<AtomicUsize>,
    active: Arc<AtomicUsize>,
    release: Arc<AtomicBool>,
}
impl Host {
    fn new(
        case: &CatalogCase,
        write: bool,
        owned: bool,
        deadline: bool,
        native_only: bool,
        second: Option<&CatalogCase>,
    ) -> Self {
        assert_eq!(case.calls.len(), 1);
        let pending_at = case
            .script
            .iter()
            .rposition(|s| {
                if write {
                    matches!(s, ScriptStep::Write(_))
                } else {
                    matches!(s, ScriptStep::Query(_, _))
                }
            })
            .unwrap();
        let (pending_message, response) = match &case.script[pending_at] {
            ScriptStep::Write(s) => (s.clone(), String::new()),
            ScriptStep::Query(s, Ok(r)) => (s.clone(), r.clone()),
            _ => panic!("Expected successful oracle step"),
        };
        let mut prefix = case.script[..pending_at].to_vec();
        if let Some(second) = second {
            assert_eq!(pending_at + 2, case.script.len());
            prefix.extend(
                second
                    .script
                    .iter()
                    .filter(|s| !matches!(s, ScriptStep::Close(_)))
                    .cloned(),
            );
        }
        if owned {
            prefix.push(ScriptStep::Close(Ok(())));
        }
        Self {
            expiry: Default::default(),
            script: crate::trusted_script(prefix),
            pending_at,
            pending_message,
            pending_write: write,
            response,
            deadline,
            native_only,
            calls: Arc::new(AtomicUsize::new(0)),
            active: Arc::new(AtomicUsize::new(0)),
            release: Arc::new(AtomicBool::new(false)),
        }
    }
    fn step(&self, message: &str, write: bool) -> bool {
        let index = self.calls.fetch_add(1, Ordering::SeqCst);
        if index == self.pending_at {
            assert_eq!(message, self.pending_message);
            assert_eq!(write, self.pending_write);
            true
        } else {
            false
        }
    }
    fn sync_pending(&self) -> Result<String> {
        self.active.fetch_add(1, Ordering::SeqCst);
        let _guard = Active(self.active.clone());
        self.expiry.wait();
        Err(DriverError::new(
            ErrorKind::Timeout,
            "Independent pending-host deadline",
        ))
    }
    async fn pending(&self) -> Result<String> {
        self.active.fetch_add(1, Ordering::SeqCst);
        let _guard = Active(self.active.clone());
        if self.deadline {
            self.expiry.wait_async().await;
            Err(DriverError::new(
                ErrorKind::Timeout,
                "Independent pending-host deadline",
            ))
        } else {
            std::future::poll_fn(|_| {
                if self.release.load(Ordering::SeqCst) {
                    Poll::Ready(Ok(self.response.clone()))
                } else {
                    Poll::Pending
                }
            })
            .await
        }
    }
}
struct Active(Arc<AtomicUsize>);
impl Drop for Active {
    fn drop(&mut self) {
        assert_eq!(self.0.fetch_sub(1, Ordering::SeqCst), 1);
    }
}
struct SyncIo {
    host: Host,
    inner: Box<dyn MessageIo>,
}
struct NativeIo {
    host: Host,
    inner: Box<dyn AsyncMessageIo>,
}
impl Connector for Host {
    fn open(&self, context: &OpenContext<'_>) -> Result<Box<dyn MessageIo>> {
        assert!(!self.native_only, "Native path used sync acquisition");
        Ok(Box::new(SyncIo {
            host: self.clone(),
            inner: Connector::open(&self.script, context)?,
        }))
    }
}
impl AsyncConnector for Host {
    fn open<'a>(
        &'a self,
        context: &'a OpenContext<'_>,
    ) -> DriverFuture<'a, Box<dyn AsyncMessageIo>> {
        Box::pin(async move {
            Ok(Box::new(NativeIo {
                host: self.clone(),
                inner: AsyncConnector::open(&self.script, context).await?,
            }) as Box<dyn AsyncMessageIo>)
        })
    }
}
impl MessageIo for SyncIo {
    fn capabilities(&self) -> instrument_scpi::MessageCapabilities {
        self.inner.capabilities()
    }
    fn write(&mut self, message: &str) -> Result<()> {
        assert!(!self.host.native_only);
        if self.host.step(message, true) {
            self.host.sync_pending().map(|_| ())
        } else {
            self.inner.write(message)
        }
    }
    fn query(&mut self, message: &str) -> Result<String> {
        assert!(!self.host.native_only);
        if self.host.step(message, false) {
            self.host.sync_pending()
        } else {
            self.inner.query(message)
        }
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
impl AsyncMessageIo for NativeIo {
    fn capabilities(&self) -> instrument_scpi::MessageCapabilities {
        self.inner.capabilities()
    }
    fn write<'a>(&'a mut self, message: &'a str) -> DriverFuture<'a, ()> {
        Box::pin(async move {
            if self.host.step(message, true) {
                self.host.pending().await.map(|_| ())
            } else {
                self.inner.write(message).await
            }
        })
    }
    fn query<'a>(&'a mut self, message: &'a str) -> DriverFuture<'a, String> {
        Box::pin(async move {
            if self.host.step(message, false) {
                self.host.pending().await
            } else {
                self.inner.query(message).await
            }
        })
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
fn poll_to_host<F: Future>(mut future: Pin<&mut F>, host: &Host) {
    // TestKit intentionally yields at every prefix step. Reach the genuinely
    // pending target, rather than mistaking an ordinary scheduling yield for IO.
    for _ in 0..host.pending_at + 4 {
        assert!(poll_once(future.as_mut()).is_pending());
        if host.active.load(Ordering::SeqCst) == 1 {
            return;
        }
    }
    panic!("Did not reach the pending host target");
}
pub async fn run() -> Result<()> {
    let cases = cases();
    for (read_id, write_id) in SCOPES {
        for (write, id) in [(false, Some(read_id)), (true, write_id)] {
            let Some(id) = id else { continue };
            let case = &cases[id];
            let request = case.calls[0].clone();
            for ownership in [ConnectionOwnership::Owned, ConnectionOwnership::Borrowed] {
                let owned = ownership == ConnectionOwnership::Owned;
                let host = Host::new(case, write, owned, false, true, None);
                let f = factory(id, &host)?;
                let registry = DriverRegistry::new(vec![f])?;
                let handle = registry
                    .open_native(&candidate(id), &selection(id), &BTreeSet::new(), ownership)
                    .await?;
                drop(handle.invoke_async(request.clone()));
                assert_eq!(host.calls.load(Ordering::SeqCst), 0);
                let mut future = Box::pin(handle.invoke_async(request.clone()));
                poll_to_host(future.as_mut(), &host);
                assert_eq!(host.active.load(Ordering::SeqCst), 1);
                drop(future);
                assert_eq!(host.active.load(Ordering::SeqCst), 0);
                let calls = host.calls.load(Ordering::SeqCst);
                assert_eq!(
                    handle.invoke_async(request.clone()).await.unwrap_err().kind,
                    ErrorKind::SessionNeedsRecovery
                );
                handle.close(false).await?;
                tokio::task::yield_now().await;
                assert_eq!(host.calls.load(Ordering::SeqCst), calls);
                assert_eq!(host.script.closes(), usize::from(owned));
                host.script.assert_complete()?;
            }
            for native in [false, true] {
                let host = Host::new(case, write, true, true, native, None);
                let f = factory(id, &host)?;
                let registry = DriverRegistry::new(vec![f])?;
                if native {
                    let handle = registry
                        .open_native(
                            &candidate(id),
                            &selection(id),
                            &BTreeSet::new(),
                            ConnectionOwnership::Owned,
                        )
                        .await?;
                    let controller = host
                        .expiry
                        .start(format!("Qualified id={id} native={native} write={write}"));
                    assert_eq!(
                        handle.invoke_async(request.clone()).await.unwrap_err().kind,
                        ErrorKind::Timeout
                    );
                    assert_eq!(
                        handle.invoke_async(request.clone()).await.unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery
                    );
                    host.expiry.join(controller);
                    assert_eq!(
                        host.active.load(Ordering::SeqCst),
                        0,
                        "Provider active before close"
                    );
                    handle.close(false).await?;
                } else {
                    let handle = registry.open(
                        &candidate(id),
                        &selection(id),
                        &BTreeSet::new(),
                        ExecutionMode::Sync,
                        ConnectionOwnership::Owned,
                    )?;
                    let controller = host
                        .expiry
                        .start(format!("Qualified id={id} native={native} write={write}"));
                    assert_eq!(
                        handle.invoke(request.clone()).unwrap_err().kind,
                        ErrorKind::Timeout
                    );
                    assert_eq!(
                        handle.invoke(request.clone()).unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery
                    );
                    host.expiry.join(controller);
                    assert_eq!(
                        host.active.load(Ordering::SeqCst),
                        0,
                        "Provider active before close"
                    );
                    handle.close(false)?;
                }
                assert_eq!(host.calls.load(Ordering::SeqCst), host.pending_at + 1);
                assert_eq!(host.active.load(Ordering::SeqCst), 0);
                host.script.assert_complete()?;
                assert_eq!(host.script.closes(), 1);
            }
        }
        // Suspend the final query while a second operation queues behind the same
        // handle. For a module parent, the second operation is a relay view.
        let first = &cases[read_id];
        let second = if read_id.contains("34950a") {
            &cases["keysight.34980a|E|34937a-SwitchCloseChannel-7"]
        } else {
            first
        };
        let host = Host::new(first, false, true, false, true, Some(second));
        let f = factory(read_id, &host)?;
        let registry = DriverRegistry::new(vec![f])?;
        let handle = registry
            .open_native(
                &candidate(read_id),
                &selection(read_id),
                &BTreeSet::new(),
                ConnectionOwnership::Owned,
            )
            .await?;
        let mut one = Box::pin(handle.invoke_async(first.calls[0].clone()));
        poll_to_host(one.as_mut(), &host);
        let calls = host.calls.load(Ordering::SeqCst);
        let mut two = Box::pin(handle.invoke_async(second.calls[0].clone()));
        assert!(poll_once(two.as_mut()).is_pending());
        assert_eq!(
            host.calls.load(Ordering::SeqCst),
            calls,
            "Queued operation interleaved with a transaction"
        );
        host.release.store(true, Ordering::SeqCst);
        assert_eq!(one.await?, first.expected.clone().unwrap());
        assert_eq!(two.await?, second.expected.clone().unwrap());
        handle.close(false).await?;
        host.script.assert_complete()?;
        assert_eq!(host.active.load(Ordering::SeqCst), 0);
        assert_eq!(host.script.closes(), 1);
    }
    println!("PASS 33210A and 33220A pending high-Z write and final status");
    println!("PASS all eight Agilent items: actual pending native reads/writes, independent sync/native deadlines, abandonment cleanup, owned/borrowed lifetime and whole-operation/sibling-view serialization");
    Ok(())
}
