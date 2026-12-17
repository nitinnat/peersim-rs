use crate::registry::Registry;
use crate::sim::SimRng;

pub fn register<R: SimRng>(_r: &mut Registry<R>) {}
