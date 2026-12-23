use peersim_javarand::JavaRandom;
use peersim_core::{Registry, TraceObserver};
use std::io::{self, BufRead};

fn main() -> io::Result<()> {
    let registry = Registry::<JavaRandom<TraceObserver<peersim_trace::NullTracer>>>::new();
    let classpath = include_str!("../src/classpath.txt");
    let no_string = include_str!(
        "../src/components/wave3_misc/no_string_constructor.txt"
    );
    let mut missing = 0;
    for line in io::stdin().lock().lines() {
        let line = line?;
        let (class, role) = line.split_once('\t').unwrap();
        let present = classpath.lines().any(|name| name == class)
            && !no_string.lines().any(|row| row.split_once('\t').unwrap().0 == class);
        let supported = match role {
            "protocol" => registry.get(class).is_some_and(|entry| entry.protocol.is_some()),
            "control" => registry.get(class).is_some_and(|entry| entry.control.is_some()),
            "node_initializer" => registry
                .get(class)
                .is_some_and(|entry| entry.node_initializer.is_some()),
            "next_cycle" => registry.get(class).is_some_and(|entry| entry.next_cycle.is_some()),
            "other" | "node" | "eventqueue" | "random" | "stdout" => continue,
            _ => panic!("unknown role {role}"),
        };
        if !present || !supported {
            eprintln!("Missing {role} registration for {class}");
            missing += 1;
        }
    }
    if missing > 0 {
        std::process::exit(1);
    }
    Ok(())
}
