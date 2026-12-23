//! Inputs Java answers with a `StackOverflowError`, whose exact threshold depends on
//! the JVM stack. The port must stay within its own stack and fail the same way.

use peersim_config::{BigInt, Config, ConfigError, Number, Properties};

fn config(text: &str) -> Config {
    let mut properties = Properties::new();
    properties.compat_1_0_5 = true;
    properties.load_parsed(text).unwrap();
    Config::new(properties).unwrap()
}

fn is_null_result(result: Result<i32, ConfigError>) -> bool {
    matches!(
        result,
        Err(ConfigError::Java {
            class: "java.lang.NullPointerException",
            ..
        })
    )
}

#[test]
fn unbounded_reference_chain_ends_as_stack_overflow() {
    let c = config("expressions.maxdepth 1000000\nloop loop+1");
    assert_eq!(
        c.get_int("loop"),
        Err(ConfigError::Java {
            class: "java.lang.StackOverflowError",
            message: None
        })
    );
}

#[test]
fn deep_nesting_is_a_failed_parse() {
    let parens = format!("p {}1{}", "(".repeat(100_000), ")".repeat(100_000));
    assert!(is_null_result(config(&parens).get_int("p")));
    let minuses = format!("m {}1", "-".repeat(100_000));
    assert!(is_null_result(config(&minuses).get_int("m")));
}

#[test]
fn long_flat_expression_evaluates() {
    let sum = format!("s 1{}", "+1".repeat(100_000));
    assert_eq!(config(&sum).get_int("s"), Ok(100_001));
}

#[test]
fn number_keeps_full_precision() {
    let c = config("big 2^100\nhalf 1/2.0");
    assert_eq!(
        c.get_number("big"),
        Ok(Number::Int(BigInt::from(1u8) << 100))
    );
    assert_eq!(c.get_number("half"), Ok(Number::Double(0.5)));
    assert_eq!(c.get_int("big"), Ok(0));
    assert_eq!(c.get_double("big"), Ok(2f64.powi(100)));
}
