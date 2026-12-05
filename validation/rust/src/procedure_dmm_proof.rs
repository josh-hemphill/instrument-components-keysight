//! Actual owned DMM READ, provider lifetime and explicit recovery on one handle.
use crate::procedure_budget_proof::Gate;
use crate::procedure_proof::Handle;
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::qualified_scpi as q;
use instrument_runtime::*;
use instrument_scpi::{coordination::*, *};
use instrument_testkit::*;
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
struct ReleaseGate(Arc<Gate>);
impl Drop for ReleaseGate {
    fn drop(&mut self) {
        self.0.release();
    }
}
#[derive(Default)]
struct Counts {
    reads: AtomicUsize,
    clears: AtomicUsize,
    active: AtomicUsize,
    ended: AtomicUsize,
    dropped: AtomicBool,
}
struct Access(Arc<Counts>);
impl Access {
    fn new(c: Arc<Counts>) -> Self {
        c.active.store(1, Ordering::SeqCst);
        Self(c)
    }
}
impl Drop for Access {
    fn drop(&mut self) {
        self.0.active.store(0, Ordering::SeqCst);
        self.0.ended.fetch_add(1, Ordering::SeqCst);
    }
}
#[derive(Clone)]
struct Host {
    primary: Script,
    sibling: Script,
    gate: Arc<Gate>,
    counts: Arc<Counts>,
    late: bool,
}
struct SyncIo {
    inner: Box<dyn MessageIo>,
    gate: Arc<Gate>,
    counts: Arc<Counts>,
    late: bool,
}
struct NativeIo {
    inner: Box<dyn AsyncMessageIo>,
    gate: Arc<Gate>,
    counts: Arc<Counts>,
    late: bool,
}
impl Connector for Host {
    fn open(&self, c: &OpenContext<'_>) -> Result<Box<dyn MessageIo>> {
        if c.candidate.endpoint.address == "sibling" {
            return Connector::open(&self.sibling, c);
        }
        Ok(Box::new(SyncIo {
            inner: Connector::open(&self.primary, c)?,
            gate: self.gate.clone(),
            counts: self.counts.clone(),
            late: self.late,
        }))
    }
}
impl AsyncConnector for Host {
    fn open<'a>(&'a self, c: &'a OpenContext<'_>) -> DriverFuture<'a, Box<dyn AsyncMessageIo>> {
        Box::pin(async move {
            if c.candidate.endpoint.address == "sibling" {
                return AsyncConnector::open(&self.sibling, c).await;
            }
            Ok(Box::new(NativeIo {
                inner: AsyncConnector::open(&self.primary, c).await?,
                gate: self.gate.clone(),
                counts: self.counts.clone(),
                late: self.late,
            }) as Box<dyn AsyncMessageIo>)
        })
    }
}
fn late(start: Instant, enabled: bool) -> Result<()> {
    if enabled && start.elapsed() >= Duration::from_millis(10) {
        Err(DriverError::new(
            ErrorKind::Timeout,
            "late complete READ query drained",
        ))
    } else {
        Ok(())
    }
}
impl MessageIo for SyncIo {
    fn capabilities(&self) -> MessageCapabilities {
        self.inner.capabilities()
    }
    fn write(&mut self, m: &str) -> Result<()> {
        self.inner.write(m)
    }
    fn query(&mut self, m: &str) -> Result<String> {
        self.query_bounded(m, 256)
    }
    fn query_bounded(&mut self, m: &str, n: usize) -> Result<String> {
        if m != ":READ?" || self.counts.reads.fetch_add(1, Ordering::SeqCst) != 0 {
            return self.inner.query_bounded(m, n);
        }
        let start = Instant::now();
        let result;
        {
            let _access = Access::new(self.counts.clone());
            result = self.inner.query_bounded(m, n);
            self.gate.wait();
        }
        late(start, self.late)?;
        result
    }
    fn device_clear(&mut self) -> Result<()> {
        self.counts.clears.fetch_add(1, Ordering::SeqCst);
        self.inner.device_clear()
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
impl AsyncMessageIo for NativeIo {
    fn capabilities(&self) -> MessageCapabilities {
        self.inner.capabilities()
    }
    fn write<'a>(&'a mut self, m: &'a str) -> DriverFuture<'a, ()> {
        self.inner.write(m)
    }
    fn query<'a>(&'a mut self, m: &'a str) -> DriverFuture<'a, String> {
        self.query_bounded(m, 256)
    }
    fn query_bounded<'a>(&'a mut self, m: &'a str, n: usize) -> DriverFuture<'a, String> {
        Box::pin(async move {
            if m != ":READ?" || self.counts.reads.fetch_add(1, Ordering::SeqCst) != 0 {
                return self.inner.query_bounded(m, n).await;
            }
            let start = Instant::now();
            let result;
            // Drop ends this synthetic provider's access synchronously. There is no
            // detached worker behind this native future.
            {
                let _access = Access::new(self.counts.clone());
                result = self.inner.query_bounded(m, n).await;
                self.gate.wait_async().await;
            }
            late(start, self.late)?;
            result
        })
    }
    fn device_clear<'a>(&'a mut self) -> DriverFuture<'a, ()> {
        self.counts.clears.fetch_add(1, Ordering::SeqCst);
        self.inner.device_clear()
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
fn caps() -> MessageCapabilities {
    MessageCapabilities {
        max_body_bytes: 65536,
        raw_messages: true,
        end_of_message: true,
        status_byte: true,
        addressed_clear: true,
        bounded_queries: true,
        exclusive_session: true,
    }
}
fn recovery(h: &Handle) -> bool {
    match h {
        Handle::Sync(_) => true, // Sync quarantine is asserted by the zero-wire refusal below.
        Handle::Native(h) => h.recovery_required(),
        Handle::Worker(h, _) => h.recovery_required(),
    }
}
async fn refuse(h: &Handle, r: CatalogRequest, kind: ErrorKind, script: &Script) {
    let n = script.events().len();
    assert_eq!(h.invoke(r).await.unwrap_err().kind, kind);
    assert_eq!(script.events().len(), n, "refusal retried I/O");
}
pub async fn run() -> Result<()> {
    let fixture = crate::procedure_proof::procedure_cases::cases()
        .into_iter()
        .find(|c| c.id.ends_with("|fixed-dc-failure-clear-requalify"))
        .unwrap();
    let mut count = 0;
    for mode in 0..4 {
        for stimulus in ["caller", "board", "timeout", "transport", "late"] {
            let mut tape = fixture.script.clone();
            assert!(matches!(&tape[27],ScriptStep::Query(m,_)if m==":READ?"));
            tape[27] = ScriptStep::Query(
                ":READ?".into(),
                match stimulus {
                    "timeout" => Err(DriverError::new(ErrorKind::Timeout, "held timeout")),
                    "transport" => Err(DriverError::new(ErrorKind::Transport, "held transport")),
                    _ => Ok("+1.23456789E-02".into()),
                },
            );
            let script = Script::new(tape).with_capabilities(caps());
            let sibling_script = Script::new([
                ScriptStep::Query(":ZERO:AUTO?".into(), Ok("0".into())),
                ScriptStep::Close(Ok(())),
            ])
            .with_capabilities(caps());
            let gate = Arc::new(Gate::default());
            let counts = Arc::new(Counts::default());
            let host = Arc::new(Host {
                primary: script.clone(),
                sibling: sibling_script.clone(),
                gate: gate.clone(),
                counts: counts.clone(),
                late: stimulus == "late",
            });
            let endpoint = Endpoint {
                scheme: "scpi".into(),
                address: "primary".into(),
            };
            let other = Endpoint {
                scheme: "scpi".into(),
                address: "sibling".into(),
            };
            let board = BusCoordinator::default();
            let key = BusKey {
                provider: "held-dmm".into(),
                board: 0,
            };
            board.register_bus(key.clone(), None)?;
            let routes = [(&endpoint, 1), (&other, 2)]
                .into_iter()
                .map(|(e, p)| BusBinding {
                    endpoint: e.clone(),
                    bus: key.clone(),
                    device: DeviceAddress {
                        primary: p,
                        secondary: None,
                    },
                })
                .collect::<Vec<_>>();
            let sync = Arc::new(CoordinatedConnector::new(
                host.clone(),
                board.clone(),
                routes.clone(),
            )?);
            let native = Arc::new(CoordinatedAsyncConnector::new(host, board.clone(), routes)?);
            let factory = q::Factory::new(
                q::Model::Agilent34401A,
                [endpoint.clone(), other.clone()]
                    .into_iter()
                    .map(|endpoint| q::Binding {
                        endpoint,
                        commissioning: q::Commissioning::GpibScpiRevision2Confirmed,
                    })
                    .collect(),
                sync,
            )?
            .with_native_connector(native);
            let registry = DriverRegistry::new(vec![Arc::new(factory) as Arc<dyn DriverFactory>])?;
            let select = Selection {
                driver_id: Some("keysight.34401a".into()),
                ..Default::default()
            };
            let candidate = Candidate {
                endpoint,
                identity: Identity::default(),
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
            let sibling = registry.open(
                &Candidate {
                    endpoint: other,
                    identity: Identity::default(),
                },
                &select,
                &BTreeSet::new(),
                ExecutionMode::Sync,
                ConnectionOwnership::Owned,
            )?;
            h.invoke(fixture.calls[0].clone()).await?;
            h.invoke(fixture.calls[1].clone()).await?;
            let caller = instrument_api::cancellation::CancellationFlag::default();
            let worker_flag = caller.clone();
            let state = counts.clone();
            let bus_cancel = stimulus == "board" || stimulus == "caller" && mode == 3;
            let worker = std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(async move{
    let outcome=if stimulus=="caller"&&matches!(mode,1|2){
     let mut request=Box::pin(h.invoke(CatalogRequest::DmmPollVoltageDc));
     let completed=tokio::select!{r=&mut request=>Some(r),_=async{while !worker_flag.is_cancelled(){tokio::time::sleep(Duration::from_millis(1)).await;}}=>None};
     drop(request);
     if let Some(r)=completed{r}else{state.dropped.store(true,Ordering::SeqCst);if let Handle::Worker(w,_)=&h{assert!(w.draining(),"dropped polling waiter lost draining");}Err(DriverError::new(ErrorKind::Cancelled,"test observed dropped invocation; no sample"))}
    }else if stimulus=="caller"&&mode==0{let _scope=worker_flag.enter();h.invoke(CatalogRequest::DmmPollVoltageDc).await}else{h.invoke(CatalogRequest::DmmPollVoltageDc).await};
    (h,outcome)
   })
            });
            let _release_on_failure = ReleaseGate(gate.clone());
            gate.entered();
            assert_eq!(counts.active.load(Ordering::SeqCst), 1);
            let queued = std::thread::spawn(move || {
                let r = sibling.invoke(CatalogRequest::DmmReadAutoZero);
                (sibling, r)
            });
            let until = Instant::now();
            while board.snapshot(&key)?.pending != 1 {
                assert!(
                    until.elapsed() < Duration::from_secs(6),
                    "sibling not queued"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            if bus_cancel {
                board.cancel_bus(&key)?;
            } else if stimulus == "caller" {
                caller.cancel();
            }
            if stimulus == "caller" && matches!(mode, 1 | 2) {
                let until = Instant::now();
                while !counts.dropped.load(Ordering::SeqCst) {
                    assert!(
                        until.elapsed() < Duration::from_secs(6),
                        "cancellation observer did not drop the invocation"
                    );
                    std::thread::sleep(Duration::from_millis(1));
                }
            } else {
                // In particular this exceeds the fake complete-query deadline;
                // native/worker future-drop ordering uses the explicit signal above.
                std::thread::sleep(Duration::from_millis(30));
            }
            if stimulus == "caller" && mode == 1 {
                assert!(
                    counts.dropped.load(Ordering::SeqCst),
                    "native invocation not dropped"
                );
                assert_eq!(counts.active.load(Ordering::SeqCst), 0);
                assert_eq!(counts.ended.load(Ordering::SeqCst), 1);
            } else {
                assert_eq!(counts.active.load(Ordering::SeqCst), 1);
                assert!(
                    board.snapshot(&key)?.active,
                    "board ended before actual READ drain"
                );
                if !bus_cancel {
                    assert!(!queued.is_finished(), "sibling overlapped READ");
                }
                if !(stimulus == "caller" && mode == 2) {
                    assert!(!worker.is_finished(), "provider returned before drain");
                }
            }
            assert_eq!(counts.reads.load(Ordering::SeqCst), 1);
            gate.release();
            let (h, outcome) = worker.join().expect("actual READ worker");
            assert_eq!(
                outcome.unwrap_err().kind,
                match stimulus {
                    "timeout" | "late" => ErrorKind::Timeout,
                    "transport" => ErrorKind::Transport,
                    _ => ErrorKind::Cancelled,
                },
                "mode{mode} {stimulus}"
            );
            let until = Instant::now();
            while matches!(&h,Handle::Worker(w,_)if w.draining()) {
                assert!(until.elapsed() < Duration::from_secs(6));
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            assert_eq!(counts.active.load(Ordering::SeqCst), 0);
            assert_eq!(counts.ended.load(Ordering::SeqCst), 1);
            assert!(recovery(&h));
            let (sibling, result) = queued.join().expect("queued sibling");
            if bus_cancel {
                assert!(matches!(
                    result.unwrap_err().kind,
                    ErrorKind::Cancelled | ErrorKind::CancelledBeforeDispatch
                ));
                assert_eq!(
                    sibling.invoke(CatalogRequest::DmmReadAutoZero)?,
                    CatalogReply::Boolean(false)
                );
            } else {
                assert_eq!(result?, CatalogReply::Boolean(false));
            }
            refuse(
                &h,
                fixture.calls[3].clone(),
                ErrorKind::SessionNeedsRecovery,
                &script,
            )
            .await;
            assert_eq!(counts.reads.load(Ordering::SeqCst), 1);
            assert_eq!(counts.clears.load(Ordering::SeqCst), 0);
            h.invoke(fixture.calls[4].clone()).await?;
            refuse(
                &h,
                fixture.calls[5].clone(),
                ErrorKind::InvalidArgument,
                &script,
            )
            .await;
            refuse(
                &h,
                fixture.calls[6].clone(),
                ErrorKind::InvalidArgument,
                &script,
            )
            .await;
            for (i, r) in fixture.calls.iter().enumerate().skip(7) {
                let result = h.invoke(r.clone()).await?;
                if i + 1 == fixture.calls.len() {
                    assert_eq!(result, fixture.expected.clone().unwrap());
                }
            }
            assert_eq!(counts.reads.load(Ordering::SeqCst), 2);
            assert_eq!(counts.clears.load(Ordering::SeqCst), 1);
            assert!(!board.snapshot(&key)?.active);
            h.close().await?;
            sibling.close(false)?;
            script.assert_complete()?;
            sibling_script.assert_complete()?;
            if mode >= 2 {
                script.assert_thread_affinity()?;
            }
            count += 1;
        }
    }
    println!("PASS actual 34401A held READ cancellation/board/timeout/transport/late drain and explicit requalification:{count} scenarios");
    Ok(())
}
