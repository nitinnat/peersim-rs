use crate::components::vector::SingleValueHolder;
use crate::network::NodeId;
use crate::protocol::{CdProtocol, Protocol, SingleValue};
use crate::reflect::Method;
use crate::sim::SimRng;

/// `peersim.vector.TestVectors`: a `SingleValueHolder` with one more value of each of the
/// other numeric types, for testing the vector package.
pub struct TestVectors {
    base: SingleValueHolder,
    fvalue: Vec<f32>,
    ivalue: Vec<i32>,
    lvalue: Vec<i64>,
}

impl TestVectors {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        TestVectors {
            base: SingleValueHolder::new("peersim.vector.TestVectors"),
            fvalue: vec![0.0],
            ivalue: vec![0],
            lvalue: vec![0],
        }
    }
}

impl<R: SimRng> Protocol<R> for TestVectors {
    fn java_class(&self) -> &'static str {
        "peersim.vector.TestVectors"
    }

    fn clone_node(&mut self, from: NodeId) {
        self.base.clone_node(from);
        self.fvalue.push(self.fvalue[from.slot()]);
        self.ivalue.push(self.ivalue[from.slot()]);
        self.lvalue.push(self.lvalue[from.slot()]);
    }

    fn clone_into(&mut self, from: NodeId, to: NodeId) {
        self.base.clone_into(from, to);
        self.fvalue[to.slot()] = self.fvalue[from.slot()];
        self.ivalue[to.slot()] = self.ivalue[from.slot()];
        self.lvalue[to.slot()] = self.lvalue[from.slot()];
    }

    fn cd(&mut self) -> Option<&mut dyn CdProtocol<R>> {
        None
    }

    fn single_value(&self) -> Option<&dyn SingleValue> {
        Some(&self.base)
    }

    fn single_value_mut(&mut self) -> Option<&mut dyn SingleValue> {
        Some(&mut self.base)
    }

    fn methods(&self) -> Vec<Method<R>> {
        let mut methods = Method::inherited(self);
        methods.extend([
            Method::getter("getIValue", |p: &Self, n| p.ivalue[n.slot()]),
            Method::setter("setIValue", |p: &mut Self, n, v| p.ivalue[n.slot()] = v),
            Method::getter("getFValue", |p: &Self, n| p.fvalue[n.slot()]),
            Method::setter("setFValue", |p: &mut Self, n, v| p.fvalue[n.slot()] = v),
            Method::getter("getLValue", |p: &Self, n| p.lvalue[n.slot()]),
            Method::setter("setLValue", |p: &mut Self, n, v| p.lvalue[n.slot()] = v),
        ]);
        methods
    }
}
