//! Ports of `ManiaReplayFrame.cs`, `ReplayFrame.cs`, and the frame container
//! used by `ManiaModAutoplay`/`ManiaAutoGenerator`.
//!
//! The C# action list uses `ManiaAction.Key1 + column`; the Rust port stores
//! the column indices directly.

/// A single replay frame with the columns pressed after this timestamp.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManiaReplayFrame {
    pub time: f64,
    pub actions: Vec<i32>,
}

impl ManiaReplayFrame {
    pub fn new(time: f64, actions: Vec<i32>) -> Self {
        Self { time, actions }
    }
}

/// Replay produced by the mania autoplay generator.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ManiaReplay {
    pub frames: Vec<ManiaReplayFrame>,
}

impl ManiaReplay {
    pub fn new(frames: Vec<ManiaReplayFrame>) -> Self {
        Self { frames }
    }

    /// Returns the frame active at `time` (the latest frame at or before it).
    ///
    /// This is the state used by the C# framed replay input handler once the
    /// current frame has been selected.
    pub fn frame_at(&self, time: f64) -> Option<&ManiaReplayFrame> {
        let index = self.frames.partition_point(|frame| frame.time <= time);
        index.checked_sub(1).map(|index| &self.frames[index])
    }

    /// Columns pressed in the state active at `time`.
    pub fn actions_at(&self, time: f64) -> &[i32] {
        self.frame_at(time)
            .map(|frame| frame.actions.as_slice())
            .unwrap_or(&[])
    }
}
