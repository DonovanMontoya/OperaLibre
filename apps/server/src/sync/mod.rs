//! Follow-along sync generation: job queue, checkpointing, scope planning,
//! windowed recognition/alignment, and external runtime management.

mod aligner;
mod api;
mod generation;
mod inputs;
mod planning;
mod queue;
mod runtime;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use api::sync_file_book_id;
pub(crate) use api::{
    ParsedMaps, alignment_status, enqueue_sync_batch, enqueue_sync_map, generate_sync_map,
    get_sync_index, get_sync_map,
};
#[cfg(test)]
pub(crate) use generation::SyncChapterInput;
pub(crate) use generation::{
    SyncAlignmentScope, SyncTrackInput, run_sync_generation, scope_audio_seconds, sync_inputs,
};
pub(crate) use inputs::sweep_input_copies;
pub(crate) use planning::{plan_scopes, scope_transcript};
#[cfg(test)]
pub(crate) use queue::resume_pending_jobs;
pub(crate) use queue::{
    SYNC_GENERATE_JOB_KIND, SyncUpdatePause, claim_sync_slot, control_sync_job, pause_for_update,
    prune_sync_results, remove_sync_job, restore_queue, resume_queue, save_queue,
};
pub(crate) use runtime::{
    ALIGNMENT_COMMAND_TIMEOUT, AlignmentConfig, extract_alignment_audio, read_cli_output,
    run_alignment_cli,
};

use self::{aligner::*, api::*, generation::*, planning::*, queue::*, runtime::*};

/// Source files hashed into sync checkpoints so any sync-pipeline change
/// invalidates stale checkpoint state.
pub(super) const SOURCE_FINGERPRINT_PARTS: &[&str] = &[
    include_str!("mod.rs"),
    include_str!("queue.rs"),
    include_str!("api.rs"),
    include_str!("generation.rs"),
    include_str!("inputs.rs"),
    include_str!("planning.rs"),
    include_str!("aligner.rs"),
    include_str!("runtime.rs"),
];
