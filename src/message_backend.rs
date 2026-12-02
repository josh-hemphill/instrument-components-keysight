//! Vendor-local admission helpers; transaction policy is shared SDK code.
use instrument_api::*;
#[cfg(feature = "async")]
pub(crate) use instrument_scpi::procedural::AsyncDevice;
pub(crate) use instrument_scpi::procedural::{Device, Engine, Step};
use std::collections::BTreeSet;
pub(crate) fn error(kind: ErrorKind, message: &str) -> DriverError {
    DriverError::new(kind, message)
}
pub(crate) fn endpoint_key(endpoint: &Endpoint) -> (String, String) {
    (
        endpoint.scheme.trim().to_ascii_lowercase(),
        endpoint.address.clone(),
    )
}
pub(crate) fn validate_endpoint(endpoint: &Endpoint) -> Result<()> {
    if !endpoint.scheme.trim().eq_ignore_ascii_case("hpib") || endpoint.address.trim().is_empty() {
        return Err(error(
            ErrorKind::InvalidArgument,
            "Nonempty hpib endpoint required",
        ));
    }
    Ok(())
}
pub(crate) fn descriptor(
    id: &str,
    model: &str,
    operations: BTreeSet<Operation>,
) -> DriverDescriptor {
    DriverDescriptor {
        id: id.into(),
        contract_major: CONTRACT_MAJOR,
        rules: ["HP", "Hewlett-Packard"]
            .into_iter()
            .map(|manufacturer| MatchRule::ExactIdentity {
                scheme: "hpib".into(),
                manufacturer: manufacturer.into(),
                model: model.into(),
            })
            .collect(),
        operations,
    }
}
pub(crate) fn modes(native: bool) -> BTreeSet<ExecutionMode> {
    let result = BTreeSet::from([ExecutionMode::Sync]);
    #[cfg(feature = "async")]
    {
        let mut result = result;
        result.insert(ExecutionMode::WorkerAsync);
        if native {
            result.insert(ExecutionMode::NativeAsync);
        }
        result
    }
    #[cfg(not(feature = "async"))]
    {
        let _ = native;
        result
    }
}
