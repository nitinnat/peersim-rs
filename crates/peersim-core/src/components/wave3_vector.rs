//! The rest of `peersim.vector`, and `peersim.dynamics.MethodInvoker`, which looks up
//! protocol methods by name in the same way.

mod compare;
mod controls;
mod method_invoker;
mod test_vectors;

pub use compare::{SingleValueComparator, VectorComparator};
pub use controls::{InitVectFromFile, Normalizer, VectAngle, VectCopy};
pub use method_invoker::MethodInvoker;
pub use test_vectors::TestVectors;

use crate::registry::Registry;
use crate::sim::SimRng;

pub fn register<R: SimRng>(r: &mut Registry<R>) {
    r.protocol("peersim.vector.TestVectors", |_, _| {
        Ok(Box::new(TestVectors::new()))
    });
    r.control("peersim.vector.Normalizer", |p, s| {
        Ok(Box::new(Normalizer::new(p, s)?))
    });
    r.control("peersim.vector.VectCopy", |p, _| {
        Ok(Box::new(VectCopy::new(p)))
    });
    r.node_initializer("peersim.vector.VectCopy", |p, _| {
        Ok(Box::new(VectCopy::new(p)))
    });
    r.control("peersim.vector.VectAngle", |p, _| {
        Ok(Box::new(VectAngle::new(p)))
    });
    r.control("peersim.vector.InitVectFromFile", |p, s| {
        Ok(Box::new(InitVectFromFile::new(p, s)?))
    });
    r.control("peersim.dynamics.MethodInvoker", |p, s| {
        Ok(Box::new(MethodInvoker::new(p, s)?))
    });
    r.node_initializer("peersim.dynamics.MethodInvoker", |p, s| {
        Ok(Box::new(MethodInvoker::new(p, s)?))
    });
}
