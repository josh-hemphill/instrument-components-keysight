#![cfg(feature = "async")]
use instrument_api::{catalog::*, *};
use instrument_driver_keysight::qualified_scpi as q;
use instrument_runtime::{DriverRegistry, Selection};
use instrument_testkit::{Script, ScriptStep};
use std::{collections::BTreeSet, sync::Arc};
#[tokio::test]
async fn conditioned_counter_requires_exclusive_host_without_traffic() -> Result<()> {
    for mode in 0..4 {
        let script = Script::new([ScriptStep::Close(Ok(()))]);
        let endpoint = Endpoint {
            scheme: "scpi".into(),
            address: "exclusive-admission".into(),
        };
        let factory = q::Factory::new(
            q::Model::Agilent53132A,
            vec![q::Binding {
                endpoint: endpoint.clone(),
                commissioning: q::Commissioning::GpibScpiConfirmed,
            }],
            Arc::new(script.clone()),
        )?
        .with_native_connector(Arc::new(script.clone()));
        let registry = DriverRegistry::new(vec![Arc::new(factory) as Arc<dyn DriverFactory>])?;
        let candidate = Candidate {
            endpoint,
            identity: Default::default(),
        };
        let select = Selection {
            driver_id: Some("keysight.53132a".into()),
            ..Default::default()
        };
        let request = CatalogRequest::CounterMeasureFrequency;
        if mode == 0 {
            let h = registry.open(
                &candidate,
                &select,
                &BTreeSet::new(),
                ExecutionMode::Sync,
                ConnectionOwnership::Owned,
            )?;
            assert_eq!(
                h.invoke(request).unwrap_err().kind,
                ErrorKind::UnsupportedOperation
            );
            h.close(false)?;
        } else if mode == 1 {
            let h = registry
                .open_native(
                    &candidate,
                    &select,
                    &BTreeSet::new(),
                    ConnectionOwnership::Owned,
                )
                .await?;
            assert_eq!(
                h.invoke_async(request).await.unwrap_err().kind,
                ErrorKind::UnsupportedOperation
            );
            h.close(false).await?;
        } else {
            let h = registry
                .open_worker(
                    &candidate,
                    &select,
                    &BTreeSet::new(),
                    ConnectionOwnership::Owned,
                )
                .await?;
            let e = if mode == 2 {
                h.invoke_async(request).await.unwrap_err()
            } else {
                h.invoke(request).unwrap_err()
            };
            assert_eq!(e.kind, ErrorKind::UnsupportedOperation);
            h.close(false).await?;
            script.assert_thread_affinity()?;
        }
        script.assert_complete()?;
        assert_eq!(script.opens(), 1);
        assert_eq!(script.closes(), 1);
    }
    Ok(())
}
