//! Java class names to Rust constructors.

use crate::error::SimResult;
use crate::protocol::{Control, NextCycleEvent, NodeInitializer, Protocol};
use crate::sim::{Sim, SimRng};
use peersim_config::{short_class_name, ClassRegistry};
use std::cell::OnceCell;
use std::collections::HashMap;

/// The Java constructor taking the component's configuration prefix.
pub type Ctor<R, T> = fn(&str, &mut Sim<R>) -> SimResult<Box<T>>;

/// One constructor per Java type the class can be used as.
pub struct ClassEntry<R: SimRng> {
    pub protocol: Option<Ctor<R, dyn Protocol<R>>>,
    pub control: Option<Ctor<R, dyn Control<R>>>,
    pub node_initializer: Option<Ctor<R, dyn NodeInitializer<R>>>,
    pub next_cycle: Option<Ctor<R, dyn NextCycleEvent<R>>>,
    /// The static initializer of the class, run when a configuration first names it.
    pub static_init: Option<fn(&mut Sim<R>) -> SimResult<()>>,
}

impl<R: SimRng> Default for ClassEntry<R> {
    fn default() -> Self {
        ClassEntry {
            protocol: None,
            control: None,
            node_initializer: None,
            next_cycle: None,
            static_init: None,
        }
    }
}

/// Every class a configuration may name. It starts with the names found on the oracle's
/// classpath, so short names resolve, clash and fail as they do there; a class with a name
/// but no constructor is reported as unsupported when a configuration uses it.
pub struct Registry<R: SimRng> {
    names: Vec<String>,
    classes: OnceCell<ClassRegistry>,
    entries: HashMap<String, ClassEntry<R>>,
    /// Classes of this crate that PeerSim does not have. They are not in `names`, so that they
    /// clash with no other class.
    added: Vec<&'static str>,
    /// The initial value of `Sim::reuse_slots`. Registering a component turns it off, because
    /// its class may not meet the conditions given there.
    pub reuse_slots: bool,
}

impl<R: SimRng> Default for Registry<R> {
    fn default() -> Self {
        Registry {
            names: include_str!("classpath.txt")
                .lines()
                .map(str::to_string)
                .collect(),
            classes: OnceCell::new(),
            entries: HashMap::new(),
            added: Vec::new(),
            reuse_slots: false,
        }
    }
}

impl<R: SimRng> Registry<R> {
    /// The classpath of PeerSim 1.0.5 with the components this crate has ported.
    pub fn new() -> Self {
        let mut registry = Self::default();
        crate::components::register(&mut registry);
        registry.reuse_slots = true;
        registry
    }

    fn entry(&mut self, class: &str) -> &mut ClassEntry<R> {
        self.reuse_slots = false;
        if !self.entries.contains_key(class) && !self.names.iter().any(|n| n == class) {
            self.names.push(class.to_string());
            self.classes.take();
        }
        self.entries.entry(class.to_string()).or_default()
    }

    pub fn protocol(&mut self, class: &str, ctor: Ctor<R, dyn Protocol<R>>) {
        self.entry(class).protocol = Some(ctor);
    }

    pub fn control(&mut self, class: &str, ctor: Ctor<R, dyn Control<R>>) {
        self.entry(class).control = Some(ctor);
    }

    pub(crate) fn added_control(&mut self, class: &'static str, ctor: Ctor<R, dyn Control<R>>) {
        self.added.push(class);
        self.entries.entry(class.to_string()).or_default().control = Some(ctor);
    }

    /// The full name of an added class, unless other classes have its short name.
    pub(crate) fn added(&self, class: &str) -> Option<&'static str> {
        let mut added = self.added.iter().copied();
        added.find(|&name| {
            name == class || short_class_name(name) == class && self.classes().qualified_name(class).is_none()
        })
    }

    pub fn node_initializer(&mut self, class: &str, ctor: Ctor<R, dyn NodeInitializer<R>>) {
        self.entry(class).node_initializer = Some(ctor);
    }

    pub fn next_cycle(&mut self, class: &str, ctor: Ctor<R, dyn NextCycleEvent<R>>) {
        self.entry(class).next_cycle = Some(ctor);
    }

    pub fn static_init(&mut self, class: &str, init: fn(&mut Sim<R>) -> SimResult<()>) {
        self.entry(class).static_init = Some(init);
    }

    pub fn get(&self, class: &str) -> Option<&ClassEntry<R>> {
        self.entries.get(class)
    }

    pub(crate) fn classes(&self) -> &ClassRegistry {
        self.classes.get_or_init(|| ClassRegistry::new(&self.names))
    }
}
