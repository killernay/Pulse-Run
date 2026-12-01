//! Typed workout payloads for [`Client::upload_workout`](crate::Client::upload_workout).
//!
//! Port of python-garminconnect's `workout.py`: the same IDs, keys and default shapes. Every
//! struct keeps an `extra` map (flattened) so fields Garmin accepts but this module does not
//! model, such as `targetValueOne`/`targetValueTwo` for a heart-rate range, can be set.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Sport type IDs.
pub mod sport {
    pub const RUNNING: i64 = 1;
    pub const CYCLING: i64 = 2;
    pub const SWIMMING: i64 = 3;
    pub const WALKING: i64 = 4;
    pub const MULTI_SPORT: i64 = 5;
    pub const FITNESS_EQUIPMENT: i64 = 6;
    pub const HIKING: i64 = 7;
    pub const OTHER: i64 = 8;
}

/// Step type IDs.
pub mod step {
    pub const WARMUP: i64 = 1;
    pub const COOLDOWN: i64 = 2;
    pub const INTERVAL: i64 = 3;
    pub const RECOVERY: i64 = 4;
    pub const REST: i64 = 5;
    pub const REPEAT: i64 = 6;
}

/// End condition type IDs.
pub mod condition {
    pub const DISTANCE: i64 = 1;
    pub const TIME: i64 = 2;
    pub const HEART_RATE: i64 = 3;
    pub const CALORIES: i64 = 4;
    pub const CADENCE: i64 = 5;
    pub const POWER: i64 = 6;
    pub const ITERATIONS: i64 = 7;
}

/// Target type IDs.
pub mod target {
    pub const NO_TARGET: i64 = 1;
    pub const POWER: i64 = 2;
    pub const CADENCE: i64 = 3;
    pub const HEART_RATE: i64 = 4;
    pub const SPEED: i64 = 5;
    pub const OPEN: i64 = 6;
}

/// A workout template.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workout {
    pub workout_name: String,
    pub sport_type: Value,
    pub estimated_duration_in_secs: i64,
    pub workout_segments: Vec<WorkoutSegment>,
    #[serde(default)]
    pub author: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSegment {
    pub segment_order: i64,
    pub sport_type: Value,
    pub workout_steps: Vec<WorkoutStep>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A step: `ExecutableStepDTO` or `RepeatGroupDTO` (the `type` field).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum WorkoutStep {
    #[serde(rename = "ExecutableStepDTO")]
    Executable(ExecutableStep),
    #[serde(rename = "RepeatGroupDTO")]
    Repeat(RepeatGroup),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutableStep {
    pub step_order: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_type: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_condition: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_condition_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_type: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_type: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equipment_type: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_step_id: Option<i64>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepeatGroup {
    pub step_order: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_type: Option<Value>,
    pub number_of_iterations: i64,
    pub workout_steps: Vec<WorkoutStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_condition: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_condition_value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_step_id: Option<i64>,
    #[serde(default)]
    pub smart_repeat: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `{"sportTypeId", "sportTypeKey", "displayOrder"}` for the sport IDs in [`sport`].
pub fn sport_type(id: i64) -> Value {
    let key = match id {
        sport::RUNNING => "running",
        sport::CYCLING => "cycling",
        sport::SWIMMING => "swimming",
        sport::WALKING => "walking",
        sport::MULTI_SPORT => "multi_sport",
        sport::FITNESS_EQUIPMENT => "fitness_equipment",
        sport::HIKING => "hiking",
        _ => "other",
    };
    json!({ "sportTypeId": id, "sportTypeKey": key, "displayOrder": id })
}

fn no_target() -> Value {
    json!({ "workoutTargetTypeId": target::NO_TARGET, "workoutTargetTypeKey": "no.target", "displayOrder": 1 })
}

fn time_condition() -> Value {
    json!({ "conditionTypeId": condition::TIME, "conditionTypeKey": "time", "displayOrder": 2, "displayable": true })
}

fn timed_step(step_id: i64, key: &str, display: i64, seconds: f64, order: i64, target: Option<Value>) -> WorkoutStep {
    WorkoutStep::Executable(ExecutableStep {
        step_order: order,
        step_type: Some(json!({ "stepTypeId": step_id, "stepTypeKey": key, "displayOrder": display })),
        end_condition: Some(time_condition()),
        end_condition_value: Some(seconds),
        target_type: Some(target.unwrap_or_else(no_target)),
        stroke_type: None,
        equipment_type: None,
        child_step_id: None,
        extra: Map::new(),
    })
}

/// Python `create_warmup_step`.
pub fn warmup(seconds: f64, order: i64, target: Option<Value>) -> WorkoutStep {
    timed_step(step::WARMUP, "warmup", 1, seconds, order, target)
}

/// Python `create_interval_step`.
pub fn interval(seconds: f64, order: i64, target: Option<Value>) -> WorkoutStep {
    timed_step(step::INTERVAL, "interval", 3, seconds, order, target)
}

/// Python `create_recovery_step`.
pub fn recovery(seconds: f64, order: i64, target: Option<Value>) -> WorkoutStep {
    timed_step(step::RECOVERY, "recovery", 4, seconds, order, target)
}

/// Python `create_cooldown_step`.
pub fn cooldown(seconds: f64, order: i64, target: Option<Value>) -> WorkoutStep {
    timed_step(step::COOLDOWN, "cooldown", 2, seconds, order, target)
}

/// Python `create_repeat_group`.
pub fn repeat(iterations: i64, steps: Vec<WorkoutStep>, order: i64) -> WorkoutStep {
    WorkoutStep::Repeat(RepeatGroup {
        step_order: order,
        step_type: Some(json!({ "stepTypeId": step::REPEAT, "stepTypeKey": "repeat", "displayOrder": 6 })),
        number_of_iterations: iterations,
        workout_steps: steps,
        end_condition: Some(json!({
            "conditionTypeId": condition::ITERATIONS, "conditionTypeKey": "iterations", "displayOrder": 7, "displayable": false
        })),
        end_condition_value: Some(iterations as f64),
        child_step_id: None,
        smart_repeat: false,
        extra: Map::new(),
    })
}

/// A heart-rate target (`heart.rate.zone`). With `targetValueOne`/`Two` set Garmin treats it
/// as a custom bpm range.
pub fn heart_rate_target() -> Value {
    json!({ "workoutTargetTypeId": target::HEART_RATE, "workoutTargetTypeKey": "heart.rate.zone", "displayOrder": 4 })
}

impl Workout {
    /// A single-segment workout of `sport` (an ID from [`sport`]).
    pub fn new(name: impl Into<String>, sport_id: i64, estimated_secs: i64, steps: Vec<WorkoutStep>) -> Self {
        Self {
            workout_name: name.into(),
            sport_type: sport_type(sport_id),
            estimated_duration_in_secs: estimated_secs,
            workout_segments: vec![WorkoutSegment {
                segment_order: 1,
                sport_type: sport_type(sport_id),
                workout_steps: steps,
                extra: Map::new(),
            }],
            author: Map::new(),
            description: None,
            extra: Map::new(),
        }
    }

    /// A running workout (Python `RunningWorkout`).
    pub fn running(name: impl Into<String>, estimated_secs: i64, steps: Vec<WorkoutStep>) -> Self {
        Self::new(name, sport::RUNNING, estimated_secs, steps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_like_python_to_dict() {
        let w = Workout::running(
            "RW 3/1",
            2400,
            vec![warmup(300.0, 1, None), repeat(10, vec![interval(180.0, 3, None), recovery(60.0, 4, None)], 2), cooldown(300.0, 5, None)],
        );
        let v = serde_json::to_value(&w).unwrap();
        assert_eq!(v["sportType"]["sportTypeKey"], "running");
        assert_eq!(v["author"], json!({}));
        assert!(v.get("description").is_none());
        let steps = &v["workoutSegments"][0]["workoutSteps"];
        assert_eq!(steps[0]["type"], "ExecutableStepDTO");
        assert_eq!(steps[0]["endConditionValue"], 300.0);
        assert_eq!(steps[1]["type"], "RepeatGroupDTO");
        assert_eq!(steps[1]["numberOfIterations"], 10);
        assert_eq!(steps[1]["smartRepeat"], false);
        assert_eq!(steps[1]["workoutSteps"][0]["stepType"]["stepTypeKey"], "interval");
        let back: Workout = serde_json::from_value(v).unwrap();
        assert_eq!(back, w);
    }
}
