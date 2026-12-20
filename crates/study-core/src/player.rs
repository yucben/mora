//! Deep Module: Single-Clock Playback & Spoiler-Guard State Machine.
//!
//! Small interface (`SessionPlayer::dispatch(Action) -> Vec<AudioEffect>`), strict invariants:
//! - Immutable `original_start_ms` / `original_end_ms` separated from midpoint-clamped padded loop bounds.
//! - End-padding never advances the active segment cursor.
//! - Blind stages default strictly to `Hidden`; ephemeral peek resets on release or segment advance.

use crate::model::{compute_loop_window, LoopWindow, Segment, SpoilerState, StudyStage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlayerConfig {
    pub pad_start_ms: u32,
    pub pad_end_ms: u32,
    pub blind_repeats_required: u8,
    pub proportional_pause_ratio: f32,
    pub clip_duration_ms: u32,
}

impl Default for PlayerConfig {
    fn default() -> Self {
        Self {
            pad_start_ms: 100,
            pad_end_ms: 180,
            blind_repeats_required: 2,
            proportional_pause_ratio: 1.5,
            clip_duration_ms: 120_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    SetStage(StudyStage),
    PlayPause,
    ReplayCurrent,
    NextSegment,
    PrevSegment,
    SelectSegment(usize),
    /// Single-clock tick driven strictly by the active audio engine's real playhead.
    AudioClockTick { playhead_ms: u32 },
    /// Hold-to-peek key pressed: steps ephemeral hint level (1..=4).
    PeekHoldStep,
    /// Hold-to-peek key released: snaps straight back to Hidden in blind stages.
    PeekRelease,
    /// Explicit soft-gate unlock of current segment text.
    UnlockCurrentText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioEffect {
    PlayRange { start_ms: u32, end_ms: u32, fade_ms: u16 },
    Pause,
    PauseThenAutoResume { hold_ms: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionPlayer {
    pub segments: Vec<Segment>,
    pub current_idx: usize,
    pub stage: StudyStage,
    pub spoiler: SpoilerState,
    pub is_playing: bool,
    pub playhead_ms: u32,
    pub current_repeat_count: u8,
    pub config: PlayerConfig,
}

impl SessionPlayer {
    pub fn new(segments: Vec<Segment>, config: PlayerConfig) -> Self {
        let first_start = segments.first().map(|s| s.original_start_ms).unwrap_or(0);
        Self {
            segments,
            current_idx: 0,
            stage: StudyStage::BlindDictation,
            spoiler: SpoilerState::Hidden,
            is_playing: false,
            playhead_ms: first_start,
            current_repeat_count: 0,
            config,
        }
    }

    pub fn current_segment(&self) -> Option<&Segment> {
        self.segments.get(self.current_idx)
    }

    /// Computes padded loop bounds clamped to neighbor midpoints so audio never bleeds.
    pub fn active_loop_window(&self) -> Option<LoopWindow> {
        compute_loop_window(
            &self.segments,
            self.current_idx,
            self.config.clip_duration_ms,
            self.config.pad_start_ms,
            self.config.pad_end_ms,
        )
    }

    pub fn dispatch(&mut self, action: Action) -> Vec<AudioEffect> {
        match action {
            Action::SetStage(stage) => {
                self.stage = stage;
                self.spoiler = match stage {
                    StudyStage::BlindDictation | StudyStage::ExtremeRecitation => {
                        SpoilerState::Hidden
                    }
                    StudyStage::SelectClip | StudyStage::DeepUnderstanding => {
                        SpoilerState::Revealed
                    }
                };
                vec![]
            }
            Action::PlayPause => {
                if self.is_playing {
                    self.is_playing = false;
                    vec![AudioEffect::Pause]
                } else if let Some(win) = self.active_loop_window() {
                    self.is_playing = true;
                    let start = if self.playhead_ms >= win.start_ms && self.playhead_ms < win.end_ms
                    {
                        self.playhead_ms
                    } else {
                        win.start_ms
                    };
                    self.playhead_ms = start;
                    vec![AudioEffect::PlayRange {
                        start_ms: start,
                        end_ms: win.end_ms,
                        fade_ms: 15,
                    }]
                } else {
                    vec![]
                }
            }
            Action::ReplayCurrent => {
                if let Some(win) = self.active_loop_window() {
                    self.is_playing = true;
                    self.playhead_ms = win.start_ms;
                    vec![AudioEffect::PlayRange {
                        start_ms: win.start_ms,
                        end_ms: win.end_ms,
                        fade_ms: 15,
                    }]
                } else {
                    vec![]
                }
            }
            Action::NextSegment => {
                if self.current_idx + 1 < self.segments.len() {
                    self.current_idx += 1;
                    self.on_segment_changed()
                } else {
                    self.is_playing = false;
                    vec![AudioEffect::Pause]
                }
            }
            Action::PrevSegment => {
                if self.current_idx > 0 {
                    self.current_idx -= 1;
                }
                self.on_segment_changed()
            }
            Action::SelectSegment(idx) => {
                if idx < self.segments.len() {
                    self.current_idx = idx;
                    self.on_segment_changed()
                } else {
                    vec![]
                }
            }
            Action::AudioClockTick { playhead_ms } => {
                self.playhead_ms = playhead_ms;
                let Some(win) = self.active_loop_window() else {
                    return vec![];
                };
                if !self.is_playing || playhead_ms < win.end_ms {
                    return vec![];
                }
                self.current_repeat_count = self.current_repeat_count.saturating_add(1);
                self.playhead_ms = win.start_ms;
                match self.stage {
                    StudyStage::BlindDictation => {
                        self.is_playing = false;
                        vec![AudioEffect::Pause]
                    }
                    StudyStage::ExtremeRecitation => {
                        let seg_dur = win.end_ms.saturating_sub(win.start_ms);
                        let hold_ms = ((seg_dur as f32) * self.config.proportional_pause_ratio)
                            .round()
                            .clamp(600.0, 20_000.0) as u32;
                        vec![AudioEffect::PauseThenAutoResume { hold_ms }]
                    }
                    StudyStage::SelectClip | StudyStage::DeepUnderstanding => {
                        self.is_playing = false;
                        vec![AudioEffect::Pause]
                    }
                }
            }
            Action::PeekHoldStep => {
                if matches!(
                    self.stage,
                    StudyStage::BlindDictation | StudyStage::ExtremeRecitation
                ) {
                    self.spoiler = match self.spoiler {
                        SpoilerState::Hidden => SpoilerState::EphemeralHint(1),
                        SpoilerState::EphemeralHint(lvl) => {
                            SpoilerState::EphemeralHint((lvl + 1).min(4))
                        }
                        SpoilerState::Revealed => SpoilerState::Revealed,
                    };
                }
                vec![]
            }
            Action::PeekRelease => {
                if matches!(self.spoiler, SpoilerState::EphemeralHint(_)) {
                    self.spoiler = SpoilerState::Hidden;
                }
                vec![]
            }
            Action::UnlockCurrentText => {
                self.spoiler = SpoilerState::Revealed;
                vec![]
            }
        }
    }

    fn on_segment_changed(&mut self) -> Vec<AudioEffect> {
        self.current_repeat_count = 0;
        if matches!(
            self.stage,
            StudyStage::BlindDictation | StudyStage::ExtremeRecitation
        ) {
            self.spoiler = SpoilerState::Hidden;
        }
        if let Some(win) = self.active_loop_window() {
            self.playhead_ms = win.start_ms;
            self.is_playing = true;
            vec![AudioEffect::PlayRange {
                start_ms: win.start_ms,
                end_ms: win.end_ms,
                fade_ms: 15,
            }]
        } else {
            self.is_playing = false;
            vec![AudioEffect::Pause]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_segments() -> Vec<Segment> {
        vec![
            Segment {
                revision: 0,
                id: 1,
                original_start_ms: 500,
                original_end_ms: 3500,
                padded_start_ms: 400,
                padded_end_ms: 3550,
                text: "There's something so demoralizing about that attitude.".into(),
            },
            Segment {
                revision: 0,
                id: 2,
                original_start_ms: 3600,
                original_end_ms: 7200,
                padded_start_ms: 3550,
                padded_end_ms: 7380,
                text: "And Robin's learning how to keep it together.".into(),
            },
        ]
    }

    #[test]
    fn padding_clamps_to_midpoint_and_never_bleeds_into_neighbor() {
        let p = SessionPlayer::new(sample_segments(), PlayerConfig::default());
        let w = p.active_loop_window().unwrap();
        assert_eq!(w.start_ms, 400);
        assert_eq!(w.end_ms, 3550);
    }

    #[test]
    fn reaching_padded_end_never_advances_segment_cursor() {
        let mut p = SessionPlayer::new(sample_segments(), PlayerConfig::default());
        p.dispatch(Action::PlayPause);
        assert!(p.is_playing);

        let fx = p.dispatch(Action::AudioClockTick { playhead_ms: 3550 });
        assert_eq!(fx, vec![AudioEffect::Pause]);
        assert_eq!(p.current_idx, 0);
        assert_eq!(p.playhead_ms, 400);
        assert_eq!(p.current_repeat_count, 1);
    }

    #[test]
    fn ephemeral_peek_steps_and_auto_hides_on_release_or_advance() {
        let mut p = SessionPlayer::new(sample_segments(), PlayerConfig::default());
        assert_eq!(p.spoiler, SpoilerState::Hidden);

        p.dispatch(Action::PeekHoldStep);
        assert_eq!(p.spoiler, SpoilerState::EphemeralHint(1));
        p.dispatch(Action::PeekHoldStep);
        assert_eq!(p.spoiler, SpoilerState::EphemeralHint(2));

        p.dispatch(Action::PeekRelease);
        assert_eq!(p.spoiler, SpoilerState::Hidden);

        p.dispatch(Action::UnlockCurrentText);
        assert_eq!(p.spoiler, SpoilerState::Revealed);
        p.dispatch(Action::NextSegment);
        assert_eq!(p.current_idx, 1);
        assert_eq!(p.spoiler, SpoilerState::Hidden);
    }

    #[test]
    fn recitation_stage_emits_proportional_pause_for_chorusing() {
        let mut p = SessionPlayer::new(sample_segments(), PlayerConfig::default());
        p.dispatch(Action::SetStage(StudyStage::ExtremeRecitation));
        p.dispatch(Action::PlayPause);
        let fx = p.dispatch(Action::AudioClockTick { playhead_ms: 3550 });
        assert_eq!(fx, vec![AudioEffect::PauseThenAutoResume { hold_ms: 4725 }]);
    }
}
