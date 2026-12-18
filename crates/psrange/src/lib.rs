use psconfig::{Config, Number, Properties};
use pskernel::list_parser::{parse_list, ListItem, Number as ListNumber};
use std::error::Error;

pub fn values(list: &str) -> Result<Vec<String>, Box<dyn Error>> {
    Ok(parse_list(list, |expression| {
        let mut properties = Properties::new();
        properties.set("", expression);
        Config::new(properties)?
            .get_number("")
            .map(|number| match number {
                Number::Int(_) => ListNumber::Int(number.long_value()),
                Number::Double(value) => ListNumber::Double(value),
            })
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
