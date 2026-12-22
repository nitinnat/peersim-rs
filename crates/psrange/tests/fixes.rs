use psrange::values;

#[test]
fn range_ends_can_use_or() {
    assert_eq!(values("0:(0 || 1)", false).unwrap(), ["0", "1"]);
    assert_eq!(values("0:(0 || 4)*4|2", false).unwrap(), ["0", "2", "4"]);
    assert_eq!(values("1:(0 || 1)*4|*2", false).unwrap(), ["1", "2", "4"]);
    assert!(values("0:(0 || 1)", true).is_err());
}
