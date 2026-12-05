//! Actual HP3585 budget selection with a held bounded raw frame and board lease.
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::hp3585 as hp;
use instrument_runtime::*;
use instrument_scpi::coordination::*;
use instrument_scpi::*;
use instrument_testkit::*;
use std::{
    collections::BTreeSet,
    sync::{Arc, Condvar, Mutex},
    task::{Poll, Waker},
    time::{Duration, Instant},
};
#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<(bool, bool, Option<Waker>)>,
    changed: Condvar,
}
impl Gate {
    pub(super) fn entered(&self) {
        let start = Instant::now();
        let mut s = self.state.lock().unwrap();
        while !s.0 {
            assert!(start.elapsed() < Duration::from_secs(6), "D3 never entered");
            s = self
                .changed
                .wait_timeout(s, Duration::from_millis(10))
                .unwrap()
                .0;
        }
    }
    pub(super) fn wait(&self) {
        let mut s = self.state.lock().unwrap();
        s.0 = true;
        self.changed.notify_all();
        while !s.1 {
            let (n, t) = self
                .changed
                .wait_timeout(s, Duration::from_secs(6))
                .unwrap();
            s = n;
            assert!(!t.timed_out(), "bounded raw frame gate");
        }
    }
    pub(super) async fn wait_async(&self) {
        tokio::time::timeout(
            Duration::from_secs(6),
            std::future::poll_fn(|cx| {
                let mut s = self.state.lock().unwrap();
                s.0 = true;
                self.changed.notify_all();
                if s.1 {
                    Poll::Ready(())
                } else {
                    s.2 = Some(cx.waker().clone());
                    Poll::Pending
                }
            }),
        )
        .await
        .expect("bounded raw frame gate");
    }
    pub(super) fn release(&self) {
        let mut s = self.state.lock().unwrap();
        s.1 = true;
        if let Some(w) = s.2.take() {
            w.wake();
        }
        self.changed.notify_all();
    }
}
#[derive(Clone)]
struct Host {
    inner: Script,
    gate: Arc<Gate>,
}
struct SyncIo {
    inner: Box<dyn MessageIo>,
    gate: Arc<Gate>,
}
struct NativeIo {
    inner: Box<dyn AsyncMessageIo>,
    gate: Arc<Gate>,
}
impl Connector for Host {
    fn open(&self, c: &OpenContext<'_>) -> Result<Box<dyn MessageIo>> {
        Ok(Box::new(SyncIo {
            inner: Connector::open(&self.inner, c)?,
            gate: self.gate.clone(),
        }))
    }
}
impl AsyncConnector for Host {
    fn open<'a>(&'a self, c: &'a OpenContext<'_>) -> DriverFuture<'a, Box<dyn AsyncMessageIo>> {
        Box::pin(async move {
            Ok(Box::new(NativeIo {
                inner: AsyncConnector::open(&self.inner, c).await?,
                gate: self.gate.clone(),
            }) as Box<dyn AsyncMessageIo>)
        })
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
        self.inner.query(m)
    }
    fn query_bounded(&mut self, m: &str, n: usize) -> Result<String> {
        self.inner.query_bounded(m, n)
    }
    fn query_bytes(&mut self, m: &str, n: usize) -> Result<Vec<u8>> {
        let b = self.inner.query_bytes(m, n)?;
        if m == "D3,T4" {
            self.gate.wait();
        }
        Ok(b)
    }
    fn read_status_byte(&mut self, d: Duration) -> Result<u8> {
        self.inner.read_status_byte(d)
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
        self.inner.query(m)
    }
    fn query_bounded<'a>(&'a mut self, m: &'a str, n: usize) -> DriverFuture<'a, String> {
        self.inner.query_bounded(m, n)
    }
    fn query_bytes<'a>(&'a mut self, m: &'a str, n: usize) -> DriverFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let b = self.inner.query_bytes(m, n).await?;
            if m == "D3,T4" {
                self.gate.wait_async().await;
            }
            Ok(b)
        })
    }
    fn read_status_byte<'a>(&'a mut self, d: Duration) -> DriverFuture<'a, u8> {
        self.inner.read_status_byte(d)
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
pub async fn run() -> Result<()> {
    use crate::procedure_proof::Handle;
    let original = crate::procedure_proof::procedure_cases::cases()
        .into_iter()
        .find(|c| c.id.ends_with("|zero-span-fresh-high-z-dbv"))
        .unwrap();
    let rows = [
        (Some(0.25), Some(3.0), 5.0, true),
        (Some(3.0), Some(0.25), 5.0, false),
        (None, Some(0.25), 5.0, true),
        (None, Some(3.0), 0.25, false),
        (None, None, 0.25, true),
    ];
    for mode in 0..4 {
        for (request, binding, fallback, expires) in rows {
            let mut tape = original.script.clone();
            if expires {
                let last = tape
                    .iter()
                    .position(|s| matches!(s,ScriptStep::QueryBytes(m,_,_)if m=="D3,T4"))
                    .unwrap();
                tape.truncate(last + 1);
                tape.push(ScriptStep::Close(Ok(())));
            }
            let script = Script::new(tape).with_capabilities(MessageCapabilities {
                max_body_bytes: 65536,
                raw_messages: true,
                end_of_message: true,
                status_byte: true,
                addressed_clear: true,
                bounded_queries: true,
                exclusive_session: true,
            });
            let gate = Arc::new(Gate::default());
            let host = Arc::new(Host {
                inner: script.clone(),
                gate: gate.clone(),
            });
            let endpoint = Endpoint {
                scheme: "hpib".into(),
                address: "held-d3".into(),
            };
            let board = BusCoordinator::default();
            let key = BusKey {
                provider: "budget-proof".into(),
                board: 0,
            };
            board.register_bus(key.clone(), None)?;
            let routes = vec![BusBinding {
                endpoint: endpoint.clone(),
                bus: key.clone(),
                device: DeviceAddress {
                    primary: 1,
                    secondary: None,
                },
            }];
            let sync = Arc::new(CoordinatedConnector::new(
                host.clone(),
                board.clone(),
                routes.clone(),
            )?);
            let native = Arc::new(CoordinatedAsyncConnector::new(host, board.clone(), routes)?);
            let factory = hp::Factory::new(
                vec![hp::Binding {
                    endpoint: endpoint.clone(),
                    commissioning: hp::Commissioning::QualifiedNativeTraceNormalModeConfirmed,
                    sweep_timeout: binding.map(Duration::from_secs_f64),
                    ungated_zero_span_confirmed: true,
                }],
                sync,
            )?
            .with_sweep_timeout(Duration::from_secs_f64(fallback))?
            .with_native_connector(native);
            let registry = DriverRegistry::new(vec![Arc::new(factory) as Arc<dyn DriverFactory>])?;
            let candidate = Candidate {
                endpoint,
                identity: Identity::default(),
            };
            let select = Selection {
                driver_id: Some("keysight.hp3585b".into()),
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
            let worker = std::thread::spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .unwrap()
                    .block_on(async move {
                        h.invoke(CatalogRequest::SpectrumAnalyzerSetInputImpedance {
                            ohms: 1_000_000.0,
                        })
                        .await
                        .unwrap();
                        let reply = h
                            .invoke(CatalogRequest::SpectrumAnalyzerCaptureTimeTrace {
                                timeout_seconds: request,
                            })
                            .await;
                        let follow = if expires {
                            Some(
                                h.invoke(CatalogRequest::SpectrumAnalyzerReadSweepComplete {
                                    timeout_seconds: None,
                                })
                                .await
                                .unwrap_err()
                                .kind,
                            )
                        } else {
                            None
                        };
                        h.close().await.unwrap();
                        (reply, follow)
                    })
            });
            gate.entered();
            std::thread::sleep(Duration::from_millis(400));
            let held = board.snapshot(&key)?.active;
            let running = !worker.is_finished();
            gate.release();
            let (reply, follow) = worker.join().expect("held D3 worker");
            assert!(
                held && running,
                "lease/actual bounded transfer ended before drain mode{mode}"
            );
            assert!(!board.snapshot(&key)?.active);
            if expires {
                assert_eq!(reply.unwrap_err().kind, ErrorKind::Timeout);
                assert_eq!(follow, Some(ErrorKind::SessionNeedsRecovery));
            } else {
                assert_eq!(reply.unwrap(), original.expected.clone().unwrap());
            }
            script.assert_complete()?;
        }
    }
    println!("PASS actual HP3585 request/binding/factory budget precedence and held-board drain:20 scenarios");
    Ok(())
}
