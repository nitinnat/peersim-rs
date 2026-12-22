//! Parameter sweeps and configuration checks, for the stock components or a binary's own.
//!
//! [`sweep::run`] and [`check::run`] start the calling program again with its own arguments,
//! so its `main` has to reach the same call whenever it is given the same arguments.

pub mod check;
pub mod sweep;

use psconfig::{constant_number, ConfigError, Number};
use pskernel::list_parser::{parse_list, JepNumber, ListError, ListItem};

enum RangeNumber {
    Null,
    Number(Number),
}

impl JepNumber for RangeNumber {
    fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    fn is_integer(&self) -> bool {
        matches!(self, Self::Number(Number::Int(_)))
    }

    fn long_value(&self) -> i64 {
        match self {
            Self::Number(number) => number.long_value(),
            Self::Null => unreachable!(),
        }
    }

    fn double_value(&self) -> f64 {
        match self {
            Self::Number(number) => number.double_value(),
            Self::Null => unreachable!(),
        }
    }
}

pub fn values(list: &str) -> Result<Vec<String>, ListError<ConfigError>> {
    Ok(parse_list(list, |expression| {
        Ok(constant_number(expression)?.map_or(RangeNumber::Null, RangeNumber::Number))
    })?
    .into_iter()
    .map(|item| match item {
        ListItem::Literal(value) => value,
        ListItem::Long(value) => value.to_string(),
        ListItem::Double(value) => javafmt::double_to_string(value),
    })
    .collect())
}

pub fn range_parts(definition: &str) -> Option<(&str, &str)> {
    let (parameter, list) = definition.trim_end_matches(';').split_once(';')?;
    (!list.contains(';')).then_some((parameter, list))
}
