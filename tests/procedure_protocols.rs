#[cfg(feature = "async")]
#[tokio::test]
async fn independent_procedure_scenarios() -> instrument_api::Result<()> {
    procedure_proof::run().await
}

#[cfg(feature = "async")]
#[path = "../validation/rust/src/procedure_budget_proof.rs"]
mod procedure_budget_proof;
#[path = "../validation/rust/src/procedure_proof.rs"]
mod procedure_proof;
#[cfg(feature = "async")]
#[tokio::test]
async fn actual_vendor_budgets() -> instrument_api::Result<()> {
    procedure_budget_proof::run().await
}

#[cfg(not(feature = "async"))]
#[test]
fn default_feature_procedure_scenarios() -> instrument_api::Result<()> {
    procedure_proof::run_sync()
}

#[cfg(feature = "async")]
#[path = "../validation/rust/src/procedure_dmm_proof.rs"]
mod procedure_dmm_proof;
#[cfg(feature = "async")]
#[tokio::test]
async fn actual_owned_dmm_drain() -> instrument_api::Result<()> {
    procedure_dmm_proof::run().await
}
