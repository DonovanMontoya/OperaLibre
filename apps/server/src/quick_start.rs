//! The quick start experiment: whether browsers may ask for a long M4B as a
//! fragmented stream. Off until the owner turns it on, and an unreadable
//! record counts as off.
use crate::*;

const DOCUMENT: &str = "quick-start-experiment-v1";
pub(crate) const EXPERIMENT_OFF: &str = "Quick start is not turned on for this server.";

#[derive(Serialize, Deserialize)]
pub(crate) struct QuickStart {
    enabled: bool,
}

pub(crate) async fn enabled(state: &AppState) -> bool {
    state
        .database
        .read(|db| read_document(db, DOCUMENT))
        .await
        .ok()
        .flatten()
        .and_then(|payload| serde_json::from_str::<QuickStart>(&payload).ok())
        .is_some_and(|setting| setting.enabled)
}

pub(crate) async fn quick_start_experiment(
    State(state): State<AppState>,
    _: AdminUser,
) -> Json<QuickStart> {
    Json(QuickStart {
        enabled: enabled(&state).await,
    })
}

pub(crate) async fn set_quick_start_enabled(
    State(state): State<AppState>,
    _: OwnerUser,
    Json(input): Json<ExperimentalFeatureEnabled>,
) -> Result<Json<QuickStart>, ApiError> {
    let setting = QuickStart {
        enabled: input.enabled,
    };
    let payload = serde_json::to_string(&setting)
        .map_err(|_| ApiError::internal("Cannot save the quick start setting."))?;
    state
        .database
        .transaction(move |db| write_document(db, DOCUMENT, &payload))
        .await?;
    Ok(Json(setting))
}
