//! Java class names to Rust constructors.

use crate::error::SimResult;
use crate::protocol::{Control, NextCycleEvent, NodeInitializer, Protocol};
use crate::sim::{Sim, SimRng};
use peersim_config::ClassRegistry;
use std::cell::OnceCell;
use std::collections::HashMap;

/// The Java constructor taking the component's configuration prefix.
pub type Ctor<R, T> = Box<dyn Fn(&str, &mut Sim<R>) -> SimResult<Box<T>>>;

/// One constructor per Java type the class can be used as.
pub struct ClassEntry<R: SimRng> {
    pub protocol: Option<Ctor<R, dyn Protocol<R>>>,
    pub control: Option<Ctor<R, dyn Control<R>>>,
    pub node_initializer: Option<Ctor<R, dyn NodeInitializer<R>>>,
    pub next_cycle: Option<Ctor<R, dyn NextCycleEvent<R>>>,
    /// What the constructor of a node class does after that of `GeneralNode`.
    #[allow(clippy::type_complexity)]
    pub node: Option<Box<dyn Fn(&str, &mut Sim<R>) -> SimResult<()>>>,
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
            node: None,
            static_init: None,
        }
    }
}

/// Every class a configuration may name. It starts with the names found on the oracle's
/// classpath, so short names resolve, clash and fail as they do there; a class with a name
/// but no constructor is reported as unsupported when a configuration uses it.
///
/// A constructor is a closure, so it can hold data that the program has loaded. Every component
/// it builds gets the same copy:
///
/// ```
/// use peersim_core::*;
/// use std::sync::{Arc, OnceLock};
///
/// struct Report {
///     data: Arc<Vec<f64>>,
/// }
///
/// impl<R: SimRng> Control<R> for Report {
///     fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
///         sim.println(self.data.len());
///         Ok(false)
///     }
/// }
///
/// fn register<R: SimRng>(registry: &mut Registry<R>) {
///     static DATA: OnceLock<Arc<Vec<f64>>> = OnceLock::new();
///     let data = Arc::clone(DATA.get_or_init(|| Arc::new(vec![0.5; 1000]))); // or from a file
///     registry.control("user.Report", move |_, _| {
///         Ok(Box::new(Report { data: Arc::clone(&data) }))
///     });
/// }
/// ```
///
/// A parallel sweep registers the components again in each of its worker processes, or in each
/// of its threads if it runs inside the program, as from Python. The `static` lets the threads
/// share one copy. Each process loads its own. Data that depends on the configuration belongs in
/// [`Sim::statics`], where the first component that needs it can load it.
pub struct Registry<R: SimRng> {
    names: Vec<String>,
    classes: OnceCell<ClassRegistry>,
    entries: HashMap<String, ClassEntry<R>>,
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

    pub fn protocol(
        &mut self,
        class: &str,
        ctor: impl Fn(&str, &mut Sim<R>) -> SimResult<Box<dyn Protocol<R>>> + 'static,
    ) {
        self.entry(class).protocol = Some(Box::new(ctor));
    }

    pub fn control(
        &mut self,
        class: &str,
        ctor: impl Fn(&str, &mut Sim<R>) -> SimResult<Box<dyn Control<R>>> + 'static,
    ) {
        self.entry(class).control = Some(Box::new(ctor));
    }

    pub fn node_initializer(
        &mut self,
        class: &str,
        ctor: impl Fn(&str, &mut Sim<R>) -> SimResult<Box<dyn NodeInitializer<R>>> + 'static,
    ) {
        self.entry(class).node_initializer = Some(Box::new(ctor));
    }

    pub fn next_cycle(
        &mut self,
        class: &str,
        ctor: impl Fn(&str, &mut Sim<R>) -> SimResult<Box<dyn NextCycleEvent<R>>> + 'static,
    ) {
        self.entry(class).next_cycle = Some(Box::new(ctor));
    }

    /// A class that `network.node` can name. Its nodes are those of `GeneralNode`: what a Java
    /// node class keeps per node goes into a protocol. `ctor` gets the prefix `network.node` and
    /// runs once per experiment, after the protocols are built and before the nodes are, for
    /// example to read parameters into [`Sim::statics`]. `|_, _| Ok(())` ignores the class.
    pub fn node(
        &mut self,
        class: &str,
        ctor: impl Fn(&str, &mut Sim<R>) -> SimResult<()> + 'static,
    ) {
        self.entry(class).node = Some(Box::new(ctor));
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
