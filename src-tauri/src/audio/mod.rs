//! Native playback (Phase 4): decode with symphonia, convert in `pipeline`,
//! play through cpal on the `player` thread.

pub mod decode;
pub mod pipeline;
pub mod player;
