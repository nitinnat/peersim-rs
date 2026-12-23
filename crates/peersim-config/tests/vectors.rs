//! Replays oracle/vectors/peersim-config/cases/*.case and compares with the outputs
//! Driver.java produced from the real PeerSim classes (see run.sh there for the format).

use peersim_config::{expression_symbols, ClassRegistry, Config, ConfigError, FastConfig, Properties};
use std::fmt::Write;
use std::path::Path;

fn esc(s: &str) -> String {
    let mut out = String::new();
    for c in s.encode_utf16() {
        match c {
            0x5c => out.push_str("\\\\"),
            0x09 => out.push_str("\\t"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x20..=0x7e => out.push(c as u8 as char),
            _ => write!(out, "\\u{c:04x}").unwrap(),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend(c.encode_utf16(&mut [0; 2]).iter());
            continue;
        }
        out.push(match chars.next().unwrap() {
            't' => 0x09,
            'n' => 0x0a,
            'r' => 0x0d,
            'u' => u16::from_str_radix(&chars.by_ref().take(4).collect::<String>(), 16).unwrap(),
            other => other as u16,
        });
    }
    String::from_utf16(&out).unwrap()
}

fn ex(e: &ConfigError) -> String {
    format!(
        "ex\t{}\t{}",
        e.java_class(),
        e.short_message().map_or("\\0".to_string(), |m| esc(&m))
    )
}

fn res<T>(result: Result<T, ConfigError>, show: impl Fn(T) -> String) -> String {
    match result {
        Ok(v) => format!("ok {}", show(v)),
        Err(e) => ex(&e),
    }
}

fn plain<T: ToString>(result: Result<T, ConfigError>) -> String {
    res(result, |v| v.to_string())
}

fn double(result: Result<f64, ConfigError>) -> String {
    res(result, |v| {
        format!(
            "{:016x}",
            if v.is_nan() {
                f64::NAN.to_bits() & !(1 << 63)
            } else {
                v.to_bits()
            }
        )
    })
}

fn list(names: &[String]) -> String {
    let mut out = names.len().to_string();
    for n in names {
        out.push('\t');
        out.push_str(&esc(n));
    }
    out
}

fn dump_all(config: &Config, q: &mut impl FnMut(String, String)) {
    let utf16 = |a: &&str, b: &&str| a.encode_utf16().cmp(b.encode_utf16());
    let mut keys: Vec<&str> = config.properties().names().collect();
    keys.sort_by(utf16);
    let mut prefixes: Vec<&str> = keys
        .iter()
        .flat_map(|k| k.match_indices('.').map(|(i, _)| &k[..i]))
        .collect();
    prefixes.sort_by(utf16);
    prefixes.dedup();
    for k in keys {
        let p = esc(k);
        q(
            format!("string\t{p}"),
            res(config.get_string(k), |s| esc(&s)),
        );
        q(format!("int\t{p}"), plain(config.get_int(k)));
        q(format!("long\t{p}"), plain(config.get_long(k)));
        q(format!("double\t{p}"), double(config.get_double(k)));
        q(format!("bool\t{p}"), plain(config.get_boolean(k)));
    }
    for p in prefixes {
        q(
            format!("names\t{}", esc(p)),
            res(config.get_names(p), |n| list(&n)),
        );
    }
}

fn fast(config: &Config, out: &mut String, q: &mut impl FnMut(String, String)) {
    let fc = match FastConfig::new(config) {
        Ok(fc) => fc,
        Err(e) => return writeln!(out, "fast\t=>\t{}", ex(&e)).unwrap(),
    };
    let protocols = config.get_names("protocol").unwrap().len() as i32;
    writeln!(out, "fast\t=>\tok {protocols}").unwrap();
    for pid in 0..protocols {
        let n = fc.num_linkables(pid);
        q(
            format!("fast.has_linkable\t{pid}"),
            format!("ok {}", fc.has_linkable(pid)),
        );
        q(format!("fast.num_linkables\t{pid}"), format!("ok {n}"));
        q(format!("fast.linkable\t{pid}"), plain(fc.get_linkable(pid)));
        for j in 0..=n {
            q(
                format!("fast.linkable_at\t{pid}\t{j}"),
                plain(fc.get_linkable_at(pid, j)),
            );
        }
        q(
            format!("fast.has_transport\t{pid}"),
            format!("ok {}", fc.has_transport(pid)),
        );
        q(
            format!("fast.transport\t{pid}"),
            plain(fc.get_transport(pid)),
        );
    }
}

fn run_case(case: &str) -> String {
    let mut out = String::new();
    let mut args = Vec::new();
    let mut registry = Vec::new();
    let mut config: Option<Config> = None;
    for line in case.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let arg = |i: usize| unesc(f[i]);
        match f[0] {
            "arg" => {
                args.push(arg(1));
                continue;
            }
            "registry" => {
                registry.push(arg(1));
                continue;
            }
            "symbols" => {
                let (symbols, valid) = expression_symbols(&arg(1));
                let state = if valid { "good" } else { "bad" };
                writeln!(out, "{line}\t=>\t{state}\tok {}", list(&symbols)).unwrap();
                continue;
            }
            _ => {}
        }
        if config.is_none() {
            let (properties, stderr, exited) = match Properties::from_args(&args, true) {
                Ok(loaded) => (Some(loaded.properties), loaded.stderr, false),
                Err(exit) => (None, exit.stderr, true),
            };
            if !stderr.is_empty() {
                for l in stderr.join("\n").split('\n') {
                    writeln!(out, "stderr\t{}", esc(l)).unwrap();
                }
            }
            if exited {
                out.push_str("exit\n");
                return out;
            }
            out.push_str("load\tok\n");
            match Config::new(properties.unwrap()) {
                Ok(c) => config = Some(c),
                Err(e) => {
                    writeln!(out, "config\t{}", ex(&e)).unwrap();
                    return out;
                }
            }
            out.push_str("config\tok\n");
        }
        let c = config.as_ref().unwrap();
        let mut extra = String::new();
        let mut q =
            |query: String, result: String| writeln!(extra, "{query}\t=>\t{result}").unwrap();
        let result = match f[0] {
            "contains" => format!("ok {}", c.contains(&arg(1))),
            "int" => plain(c.get_int(&arg(1))),
            "int_d" => plain(c.get_int_or(&arg(1), arg(2).parse().unwrap())),
            "long" => plain(c.get_long(&arg(1))),
            "long_d" => plain(c.get_long_or(&arg(1), arg(2).parse().unwrap())),
            "double" => double(c.get_double(&arg(1))),
            "double_d" => double(c.get_double_or(&arg(1), arg(2).parse().unwrap())),
            "bool" => plain(c.get_boolean(&arg(1))),
            "bool_d" => plain(c.get_boolean_or(&arg(1), arg(2).eq_ignore_ascii_case("true"))),
            "string" => res(c.get_string(&arg(1)), |s| esc(&s)),
            "string_d" => format!("ok {}", esc(&c.get_string_or(&arg(1), &arg(2)))),
            "names" => res(c.get_names(&arg(1)), |n| list(&n)),
            "pid" => plain(c.get_pid(&arg(1))),
            "pid_d" => plain(c.get_pid_or(&arg(1), arg(2).parse().unwrap())),
            "lookup" => plain(c.lookup_pid(&arg(1))),
            "lookup_i" => format!(
                "ok {}",
                c.lookup_pid_name(arg(1).parse().unwrap())
                    .map_or("\\0".to_string(), esc)
            ),
            "class" => res(
                c.get_class_name(&arg(1), &ClassRegistry::new(&registry)),
                |s| esc(&s),
            ),
            "dumpall" => {
                dump_all(c, &mut q);
                out.push_str(&extra);
                continue;
            }
            "fast" => {
                fast(c, &mut out, &mut q);
                out.push_str(&extra);
                continue;
            }
            other => panic!("unknown query {other}"),
        };
        writeln!(out, "{line}\t=>\t{result}").unwrap();
    }
    out
}

#[test]
fn matches_java_oracle() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../oracle/vectors/peersim-config");
    // config file arguments in the cases are relative to the vector directory
    std::env::set_current_dir(&dir).unwrap();
    let mut cases: Vec<_> = std::fs::read_dir("cases")
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    cases.sort();
    let (mut checked, mut failures) = (0, Vec::new());
    for path in &cases {
        let name = path.file_stem().unwrap().to_str().unwrap();
        let expected = std::fs::read_to_string(format!("expected/{name}.out")).unwrap();
        let actual = run_case(&std::fs::read_to_string(path).unwrap());
        let (expected, actual): (Vec<_>, Vec<_>) =
            (expected.lines().collect(), actual.lines().collect());
        checked += expected.len();
        let differing =
            (0..expected.len().max(actual.len())).filter(|&i| expected.get(i) != actual.get(i));
        for i in differing.clone().take(5) {
            failures.push(format!(
                "{name}:{}\n  java: {}\n  rust: {}",
                i + 1,
                expected.get(i).unwrap_or(&"<none>"),
                actual.get(i).unwrap_or(&"<none>")
            ));
        }
        let count = differing.count();
        if count > 5 {
            failures.push(format!("{name}: {} more differing lines", count - 5));
        }
    }
    println!("{} cases, {checked} vector lines checked", cases.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert!(checked > 8000, "vectors missing: only {checked} lines");
}
