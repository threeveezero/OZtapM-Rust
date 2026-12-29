//! Port of `osu.Game.Rulesets.Mania/Replays/ManiaAutoGenerator.cs`.
//!
//! The C# generator is internal and produces replay frames, not hitsound or
//! visual state. The Rust port keeps the same action-point ordering, release
//! delay, next-object-in-column lookup, and group-by-time frame construction.

use crate::mania_beatmap::ManiaBeatmap;
use crate::mania_objects::ManiaObject;
use crate::mania_replay::{ManiaReplay, ManiaReplayFrame};

pub const RELEASE_DELAY: f64 = 20.0;

#[derive(Clone, Copy, Debug)]
enum ActionPointKind {
    Hit,
    Release,
}

#[derive(Clone, Copy, Debug)]
struct ActionPoint {
    kind: ActionPointKind,
    time: f64,
    column: i32,
}

pub struct ManiaAutoGenerator<'a> {
    beatmap: &'a ManiaBeatmap,
}

impl<'a> ManiaAutoGenerator<'a> {
    pub fn new(beatmap: &'a ManiaBeatmap) -> Self {
        Self { beatmap }
    }

    /// Port of `AutoGenerator<TFrame>.Generate` + `ManiaAutoGenerator.GenerateFrames`.
    pub fn generate(&self) -> ManiaReplay {
        let mut action_points = Vec::new();

        for (index, current_object) in self.beatmap.hit_objects.iter().enumerate() {
            let next_object = self.next_object(index);
            let release_time = self.calculate_release_time(current_object, next_object);

            action_points.push(ActionPoint {
                kind: ActionPointKind::Hit,
                time: current_object.start_time(),
                column: current_object.column(),
            });
            action_points.push(ActionPoint {
                kind: ActionPointKind::Release,
                time: release_time,
                column: current_object.column(),
            });
        }

        // LINQ GroupBy preserves first-occurrence order within a group, then
        // OrderBy orders the groups by time. Stable sorting the points by time
        // is equivalent here.
        action_points.sort_by(|a, b| a.time.total_cmp(&b.time));

        let mut frames = Vec::new();
        let mut actions: Vec<i32> = Vec::new();
        let mut index = 0usize;

        while index < action_points.len() {
            let time = action_points[index].time;
            let mut group_end = index;

            while group_end < action_points.len() && action_points[group_end].time == time {
                match action_points[group_end].kind {
                    ActionPointKind::Hit => {
                        actions.push(action_points[group_end].column);
                    }
                    ActionPointKind::Release => {
                        if let Some(position) = actions
                            .iter()
                            .position(|&column| column == action_points[group_end].column)
                        {
                            actions.remove(position);
                        }
                    }
                }

                group_end += 1;
            }

            frames.push(ManiaReplayFrame::new(time, actions.clone()));
            index = group_end;
        }

        ManiaReplay::new(frames)
    }

    fn next_object(&self, current_index: usize) -> Option<&ManiaObject> {
        let desired_column = self.beatmap.hit_objects[current_index].column();

        self.beatmap.hit_objects[current_index + 1..]
            .iter()
            .find(|object| object.column() == desired_column)
    }

    fn calculate_release_time(
        &self,
        current_object: &ManiaObject,
        next_object: Option<&ManiaObject>,
    ) -> f64 {
        let end_time = current_object.end_time();
        let mut release_delay = RELEASE_DELAY;

        if let ManiaObject::Hold(hold) = current_object {
            if hold.duration > 0.0 {
                // Hold note releases must be timed exactly.
                return end_time;
            }

            // Special case for super short hold notes.
            release_delay = 1.0;
        }

        let can_delay_key_up_fully = match next_object {
            None => true,
            Some(next) => next.start_time() > end_time + release_delay,
        };

        if can_delay_key_up_fully {
            end_time + release_delay
        } else {
            let next_start = next_object.map(ManiaObject::start_time).unwrap_or(end_time);
            end_time + (next_start - end_time) * 0.9
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::legacy_beatmap_decoder::LegacyBeatmapDecoder;
    use crate::mania_beatmap_converter::ManiaBeatmapConverter;

    fn convert_map(input: &str) -> ManiaBeatmap {
        let mut decoder = LegacyBeatmapDecoder::new();
        let beatmap = decoder.decode(input);
        assert!(decoder.errors().is_empty(), "{:?}", decoder.errors());
        ManiaBeatmapConverter::new(&beatmap)
            .convert(&beatmap)
            .expect("convert")
    }

    #[test]
    fn notes_release_twenty_ms_after_start_unless_next_note_is_close() {
        let input = r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 4
OverallDifficulty: 5

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
0,192,1000,1,0,0:0:0:0:
0,192,1010,1,0,0:0:0:0:
0,192,2000,1,0,0:0:0:0:
"#;

        let beatmap = convert_map(input);
        let replay = ManiaAutoGenerator::new(&beatmap).generate();

        let frames: Vec<(f64, Vec<i32>)> = replay
            .frames
            .iter()
            .map(|frame| (frame.time, frame.actions.clone()))
            .collect();

        assert_eq!(
            frames,
            vec![
                (1000.0, vec![0]),
                // 20 ms would overlap the next note at 1010, so release 9 ms
                // after the current object's start.
                (1009.0, vec![]),
                (1010.0, vec![0]),
                (1030.0, vec![]),
                (2000.0, vec![0]),
                (2020.0, vec![]),
            ]
        );
    }

    #[test]
    fn positive_duration_holds_release_exactly_at_end_time() {
        let input = r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 4
OverallDifficulty: 5

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
0,192,1000,128,0,2000:0:0:0:0:
"#;

        let beatmap = convert_map(input);
        let replay = ManiaAutoGenerator::new(&beatmap).generate();

        assert_eq!(replay.frames.len(), 2);
        assert_eq!(replay.frames[0].time, 1000.0);
        assert_eq!(replay.frames[0].actions, vec![0]);
        assert_eq!(replay.frames[1].time, 2000.0);
        assert!(replay.frames[1].actions.is_empty());
    }

    #[test]
    fn zero_duration_hold_uses_a_one_ms_release_delay() {
        let input = r#"osu file format v14

[General]
Mode: 3

[Difficulty]
CircleSize: 4
OverallDifficulty: 5

[TimingPoints]
1000,500,4,1,0,100,1,0

[HitObjects]
0,192,1000,128,0,1000:0:0:0:0:
"#;

        let beatmap = convert_map(input);
        let replay = ManiaAutoGenerator::new(&beatmap).generate();

        assert_eq!(replay.frames.len(), 2);
        assert_eq!(replay.frames[0].time, 1000.0);
        assert_eq!(replay.frames[1].time, 1001.0);
        assert!(!replay.frames[0].actions.is_empty());
        assert!(replay.frames[1].actions.is_empty());
        assert!(beatmap.hit_objects[0].is_hold());
    }
}
