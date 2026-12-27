//! `ClassFinder`: short class names to fully-qualified ones.

use std::collections::{HashMap, HashSet};

/// `ClassFinder.getShortName`: the part after the last dot.
pub fn short_class_name(class_name: &str) -> &str {
    class_name.rsplit('.').next().unwrap_or(class_name)
}

/// The classes a configuration may name, standing in for the Java classpath.
#[derive(Clone, Debug, Default)]
pub struct ClassRegistry {
    classes: HashSet<String>,
    by_short_name: HashMap<String, String>,
}

impl ClassRegistry {
    /// Takes fully-qualified names in classpath order. A name listed twice is a class
    /// that is on the classpath twice, which makes its short name unusable.
    pub fn new<S: AsRef<str>>(class_names: impl IntoIterator<Item = S>) -> Self {
        let mut registry = Self::default();
        for name in class_names {
            let name = name.as_ref();
            registry.classes.insert(name.to_string());
            registry
                .by_short_name
                .entry(short_class_name(name).to_string())
                .and_modify(|all| {
                    all.push(',');
                    all.push_str(name);
                })
                .or_insert_with(|| name.to_string());
        }
        registry
    }

    /// Adds a class that has its short name only if no other class does.
    pub fn add_fallback(&mut self, class_name: &str) {
        self.classes.insert(class_name.to_string());
        self.by_short_name
            .entry(short_class_name(class_name).to_string())
            .or_insert_with(|| class_name.to_string());
    }

    pub fn contains(&self, class_name: &str) -> bool {
        self.classes.contains(class_name)
    }

    /// `ClassFinder.getQualifiedName`: the fully-qualified names sharing this short
    /// name, comma-separated in classpath order.
    pub fn qualified_name(&self, short_name: &str) -> Option<&str> {
        self.by_short_name.get(short_name).map(String::as_str)
    }
}
