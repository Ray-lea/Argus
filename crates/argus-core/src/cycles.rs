//! CPU usage counted from the processors' cycle counters. In a module of its
//! own because the system totals, the counters that derive it and the
//! process tracker that carries it all name it, and none of them is below
//! the others.

/// CPU usage from idle cycles, total and per logical processor, in percent.
#[derive(Clone, Debug, PartialEq)]
pub struct CycleUsage {
    pub total: f32,
    pub cores: Vec<f32>,
}
