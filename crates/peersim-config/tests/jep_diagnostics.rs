use peersim_config::{Config, Properties};
use std::path::Path;
use std::process::Command;

const EXPRESSIONS: &[&str] = &[
    "",
    " ",
    ";ignored",
    "  )",
    "1 +",
    "1 +\t",
    "1 +\r\n",
    "1 + )",
    "1 + * 2",
    "(3",
    "3)",
    "(1,2)",
    "[1",
    "[]",
    "[1,]",
    "1=2",
    "x=2",
    "x=",
    "(x=)",
    "(1+x=",
    "x )",
    "[x",
    "2 x",
    "x(2)",
    "x + (3",
    "1 @",
    r#"1 + "unterminated"#,
    r"1 * \u0029",
    r"1 + \u0020",
    "1\t)",
    "1\r\n)",
    "1\n\r)",
    "1 /*x\n*/ )",
    "1;@",
    "1/0",
    "1%0",
    "2^-1",
    r#""x"+1"#,
    r#"1 ^ "x""#,
    r#"-"x""#,
    "[1,2]",
    "1 . 2",
    "1 ^^ 2",
    "1||2",
    "1 && 2",
    "(1>0)||(2>0)",
    "!(1>0)",
    r#""x" == "y""#,
    "(1<2)<(2<3)",
    "bad + 1",
    "bad + )",
    "missing + )",
];

#[test]
#[ignore = "requires the PeerSim Java oracle on CLASSPATH"]
fn matches_java_jep_diagnostics() {
    if std::env::var_os("PSCONFIG_TEST_JEP_DIAGNOSTICS_CHILD").is_some() {
        rust_jep_diagnostics();
        return;
    }
    let rust = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "matches_java_jep_diagnostics",
            "--ignored",
            "--nocapture",
        ])
        .env("PSCONFIG_TEST_JEP_DIAGNOSTICS_CHILD", "1")
        .output()
        .unwrap();
    assert!(rust.status.success(), "{rust:?}");

    let java = Command::new("java")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/JepDiagnostics.java"))
        .args(EXPRESSIONS)
        .output()
        .unwrap();
    assert!(java.status.success(), "{java:?}");

    let java = String::from_utf8(java.stderr).unwrap();
    let rust = String::from_utf8(rust.stderr).unwrap();
    let java: Vec<_> = java.split("case: ").collect();
    let rust: Vec<_> = rust.split("case: ").collect();
    assert_eq!(java.len(), EXPRESSIONS.len() + 1);
    assert_eq!(rust.len(), java.len());
    for (java, rust) in java.iter().zip(rust.iter()) {
        assert_eq!(java, rust);
    }
}

fn rust_jep_diagnostics() {
    let mut props = Properties::new();
    props.compat_1_0_5 = true;
    props.set("bad", "1/0");
    props.set("x", "2");
    for expression in EXPRESSIONS {
        eprintln!("case: {expression}");
        props.set("value", *expression);
        let config = Config::new(props.clone()).unwrap();
        if let Err(error) = config.get_int("value") {
            eprintln!("{}", error.java_class());
        }
    }
}
