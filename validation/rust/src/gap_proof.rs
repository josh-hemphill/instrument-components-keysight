//! Typed inputs that cannot be expressed as strict JSON, and actual pending TINT cancellation.
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::qualified_scpi as q;
use instrument_runtime::{DriverRegistry, Selection};
use instrument_scpi::{AsyncConnector, AsyncMessageIo};
use instrument_testkit::{Script, ScriptStep};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

struct PendingHost {
    script: Script,
    entered: Arc<AtomicBool>,
}
struct PendingIo {
    inner: Box<dyn AsyncMessageIo>,
    entered: Arc<AtomicBool>,
    blocked: bool,
}
impl AsyncConnector for PendingHost {
    fn open<'a>(
        &'a self,
        context: &'a OpenContext<'_>,
    ) -> DriverFuture<'a, Box<dyn AsyncMessageIo>> {
        Box::pin(async move {
            Ok(Box::new(PendingIo {
                inner: AsyncConnector::open(&self.script, context).await?,
                entered: self.entered.clone(),
                blocked: false,
            }) as Box<dyn AsyncMessageIo>)
        })
    }
}
impl AsyncMessageIo for PendingIo {
    fn capabilities(&self) -> instrument_scpi::MessageCapabilities {
        self.inner.capabilities()
    }
    fn write<'a>(&'a mut self, message: &'a str) -> DriverFuture<'a, ()> {
        self.inner.write(message)
    }
    fn query<'a>(&'a mut self, message: &'a str) -> DriverFuture<'a, String> {
        self.query_bounded(message, 256)
    }
    fn query_bounded<'a>(&'a mut self, message: &'a str, max: usize) -> DriverFuture<'a, String> {
        Box::pin(async move {
            let result = self.inner.query_bounded(message, max).await?;
            if message == ":READ:TINT?" && !self.blocked {
                self.blocked = true;
                self.entered.store(true, Ordering::Release);
                // No task or IO survives future drop.
                std::future::pending::<()>().await;
            }
            Ok(result)
        })
    }
    fn device_clear(&mut self) -> DriverFuture<'_, ()> {
        self.inner.device_clear()
    }
    fn close(&mut self) -> Result<()> {
        self.inner.close()
    }
}
pub async fn run() -> Result<()> {
    let endpoint = Endpoint {
        scheme: "scpi".into(),
        address: "gap-probe".into(),
    };
    let selection = Selection {
        driver_id: Some("keysight.53132a".into()),
        ..Default::default()
    };
    let candidate = Candidate {
        endpoint: endpoint.clone(),
        identity: Default::default(),
    };
    let binding = q::Binding {
        endpoint,
        commissioning: q::Commissioning::GpibScpiConfirmed,
    };
    let script = Script::new([ScriptStep::Close(Ok(()))]).with_capabilities(super::caps());
    let registry = DriverRegistry::new(vec![Arc::new(q::Factory::new(
        q::Model::Agilent53132A,
        vec![binding.clone()],
        Arc::new(script.clone()),
    )?) as Arc<dyn DriverFactory>])?;
    let handle = registry.open(
        &candidate,
        &selection,
        &Default::default(),
        ExecutionMode::Sync,
        ConnectionOwnership::Owned,
    )?;
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            handle
                .invoke(CatalogRequest::CounterSetTimeIntervalStopDelay {
                    seconds: Some(value)
                })
                .unwrap_err()
                .kind,
            ErrorKind::InvalidArgument
        );
    }
    handle.invoke(CatalogRequest::CounterSetTimeIntervalStopDelay {
        seconds: Some(0.001),
    })?;
    handle.close(false)?;
    script.assert_complete()?;

    let cases = super::gap_cases::cases();
    let timed = cases
        .iter()
        .find(|c| c.id.ends_with("tint-0.00101"))
        .unwrap();
    let immediate = cases.iter().find(|c| c.id.ends_with("tint-None")).unwrap();
    let mut steps = timed.script[..timed.script.len() - 1].to_vec();
    steps.push(ScriptStep::DeviceClear(Ok(())));
    steps.extend(immediate.script.clone());
    let script = Script::new(steps).with_capabilities(super::caps());
    let entered = Arc::new(AtomicBool::new(false));
    let native = Arc::new(PendingHost {
        script: script.clone(),
        entered: entered.clone(),
    });
    let factory = q::Factory::new(
        q::Model::Agilent53132A,
        vec![binding],
        Arc::new(script.clone()),
    )?
    .with_native_connector(native);
    let registry = DriverRegistry::new(vec![Arc::new(factory) as Arc<dyn DriverFactory>])?;
    let handle = registry
        .open_native(
            &candidate,
            &selection,
            &Default::default(),
            ConnectionOwnership::Owned,
        )
        .await?;
    handle
        .invoke_async(CatalogRequest::CounterSetTimeIntervalStopDelay {
            seconds: Some(0.00101),
        })
        .await?;
    let request = CatalogRequest::CounterMeasureTimeInterval {
        start_channel: 1,
        stop_channel: 2,
    };
    let mut operation = Box::pin(handle.invoke_async(request.clone()));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            result=&mut operation=>panic!("TINT did not remain pending: {result:?}"),
            _=async{while !entered.load(Ordering::Acquire){tokio::task::yield_now().await;}}=>{}
        }
    })
    .await
    .expect("pending TINT admission deadline");
    drop(operation);
    assert_eq!(
        handle.invoke_async(request.clone()).await.unwrap_err().kind,
        ErrorKind::SessionNeedsRecovery
    );
    handle.invoke_async(CatalogRequest::DeviceClear).await?;
    // Dropped wire transaction invalidates staged holdoff; clear permits a new immediate TINT.
    handle.invoke_async(request).await?;
    handle.close(false).await?;
    script.assert_complete()?;
    println!("PASS actual pending native TINT cancellation, quarantine, addressed clear and immediate recovery; typed nonfinite zero-IO probes");
    Ok(())
}

pub async fn read_only_guard_health() -> Result<()> {
    for test in super::gap_cases::cases().into_iter().filter(|c| {
        matches!(
            c.id.rsplit('|').next(),
            Some(
                "legacy-dbv-refused-SpectrumAnalyzerFetchTrace"
                    | "marker-uncalibrated-I1-dBm"
                    | "marker-relative-A-minus-B"
                    | "marker-linear-voltage"
                    | "marker-missing-unit"
            )
        )
    }) {
        for mode in 0..4 {
            let mut steps = test.script[..test.script.len() - 1].to_vec();
            if test.expected_error == Some(ErrorKind::Device) {
                steps.extend([ScriptStep::DeviceClear(Ok(())), ScriptStep::Status(Ok(0))]);
            }
            steps.extend([
                ScriptStep::Status(Ok(0)),
                ScriptStep::Write("I2".into()),
                ScriptStep::Status(Ok(0)),
                ScriptStep::Close(Ok(())),
            ]);
            let script = Script::new(steps).with_capabilities(super::caps());
            let endpoint = Endpoint {
                scheme: "hpib".into(),
                address: "guard-health".into(),
            };
            let factory = super::factory("keysight.hp3585b", &endpoint, &script)?;
            let registry = DriverRegistry::new(vec![factory])?;
            let candidate = Candidate {
                endpoint,
                identity: Default::default(),
            };
            let selection = Selection {
                driver_id: Some("keysight.hp3585b".into()),
                ..Default::default()
            };
            let follow = CatalogRequest::SpectrumAnalyzerSetInputImpedance { ohms: 50.0 };
            if mode == 0 {
                let handle = registry.open(
                    &candidate,
                    &selection,
                    &Default::default(),
                    ExecutionMode::Sync,
                    ConnectionOwnership::Owned,
                )?;
                for request in &test.calls[..test.calls.len() - 1] {
                    handle.invoke(request.clone())?;
                }
                assert_eq!(
                    handle
                        .invoke(test.calls.last().unwrap().clone())
                        .unwrap_err()
                        .kind,
                    test.expected_error.unwrap()
                );
                if test.expected_error == Some(ErrorKind::Device) {
                    assert_eq!(
                        handle.invoke(follow.clone()).unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery
                    );
                    handle.invoke(CatalogRequest::DeviceClear)?;
                }
                handle.invoke(follow)?;
                handle.close(false)?;
            } else if mode == 1 {
                let handle = registry
                    .open_native(
                        &candidate,
                        &selection,
                        &Default::default(),
                        ConnectionOwnership::Owned,
                    )
                    .await?;
                for request in &test.calls[..test.calls.len() - 1] {
                    handle.invoke_async(request.clone()).await?;
                }
                assert_eq!(
                    handle
                        .invoke_async(test.calls.last().unwrap().clone())
                        .await
                        .unwrap_err()
                        .kind,
                    test.expected_error.unwrap()
                );
                if test.expected_error == Some(ErrorKind::Device) {
                    assert_eq!(
                        handle.invoke_async(follow.clone()).await.unwrap_err().kind,
                        ErrorKind::SessionNeedsRecovery
                    );
                    handle.invoke_async(CatalogRequest::DeviceClear).await?;
                }
                handle.invoke_async(follow).await?;
                handle.close(false).await?;
            } else {
                let handle = registry
                    .open_worker(
                        &candidate,
                        &selection,
                        &Default::default(),
                        ConnectionOwnership::Owned,
                    )
                    .await?;
                if mode == 2 {
                    for request in &test.calls[..test.calls.len() - 1] {
                        handle.invoke_async(request.clone()).await?;
                    }
                    assert_eq!(
                        handle
                            .invoke_async(test.calls.last().unwrap().clone())
                            .await
                            .unwrap_err()
                            .kind,
                        test.expected_error.unwrap()
                    );
                    if test.expected_error == Some(ErrorKind::Device) {
                        assert_eq!(
                            handle.invoke_async(follow.clone()).await.unwrap_err().kind,
                            ErrorKind::SessionNeedsRecovery
                        );
                        handle.invoke_async(CatalogRequest::DeviceClear).await?;
                    }
                    handle.invoke_async(follow).await?;
                } else {
                    for request in &test.calls[..test.calls.len() - 1] {
                        handle.invoke(request.clone())?;
                    }
                    assert_eq!(
                        handle
                            .invoke(test.calls.last().unwrap().clone())
                            .unwrap_err()
                            .kind,
                        test.expected_error.unwrap()
                    );
                    if test.expected_error == Some(ErrorKind::Device) {
                        assert_eq!(
                            handle.invoke(follow.clone()).unwrap_err().kind,
                            ErrorKind::SessionNeedsRecovery
                        );
                        handle.invoke(CatalogRequest::DeviceClear)?;
                    }
                    handle.invoke(follow)?;
                }
                handle.close(false).await?;
                script.assert_thread_affinity()?;
            }
            script.assert_complete()?;
        }
    }
    println!("PASS read-only refusals stay usable and post-write marker failures require clear across four frontends");
    Ok(())
}
