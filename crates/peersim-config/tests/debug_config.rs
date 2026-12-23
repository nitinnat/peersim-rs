use peersim_config::{Config, Properties};
use std::process::Command;

#[test]
fn debug_config() {
    if let Ok(mode) = std::env::var("PSCONFIG_TEST_DEBUG_MODE") {
        let mut props = Properties::new();
        props.set("blank", "");
        props.set("value", " 1.5 ");
        props.set("protocol.p", "Protocol");
        props.set("order.protocol", "p");
        if mode != "off" {
            props.set("debug.config", &mode);
        }
        let config = Config::new(props).unwrap();
        assert!(!config.contains("missing"));
        assert_eq!(config.get_int("value").unwrap(), 1);
        assert_eq!(config.get_double_or("missing", 2.0).unwrap(), 2.0);
        assert_eq!(config.get_string("value").unwrap(), "1.5");
        assert_eq!(config.get_names("protocol").unwrap(), ["protocol.p"]);
        assert_eq!(config.get_class_string("protocol.p").unwrap(), "Protocol");
        return;
    }

    for mode in ["off", "", "full", "context"] {
        let run = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "debug_config", "--nocapture"])
            .env("PSCONFIG_TEST_DEBUG_MODE", mode)
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        let stderr = String::from_utf8(run.stderr).unwrap();
        let regular = [
            "DEBUG missing = false",
            "DEBUG value = 1.5",
            "DEBUG missing = 2.0 (DEFAULT)",
            "DEBUG value =  1.5 ",
            "DEBUG include.protocol = null (DEFAULT)",
            "DEBUG order.protocol = p",
            "DEBUG protocol.p = Protocol",
        ];
        match mode {
            "off" => assert!(stderr.is_empty()),
            "full" => assert_eq!(
                stderr.lines().collect::<Vec<_>>(),
                [
                    "DEBUG blank",
                    "DEBUG debug.config = full",
                    "DEBUG order.protocol = p",
                    "DEBUG protocol.p = Protocol",
                    "DEBUG value =  1.5 ",
                ]
            ),
            "context" => {
                let mut lines = stderr.lines();
                for expected in regular {
                    assert_eq!(lines.next(), Some(expected));
                    assert!(lines
                        .next()
                        .unwrap()
                        .starts_with("  at crates/peersim-config/tests/debug_config.rs:"));
                }
                assert_eq!(lines.next(), None);
            }
            _ => assert_eq!(stderr.lines().collect::<Vec<_>>(), regular),
        }
    }
}
