//! `FastConfig`: the linkable and transport protocols of each protocol.

use crate::config::{split_non_word, Config, ConfigError, PAR_PROT};

const PAR_LINKABLE: &str = "linkable";
const PAR_TRANSPORT: &str = "transport";

/// Like the Java class, methods taking a pid panic when it is not a protocol id.
#[derive(Clone, Debug)]
pub struct FastConfig {
    names: Vec<String>,
    links: Vec<Vec<i32>>,
    transports: Vec<i32>,
}

impl FastConfig {
    /// Fails where the Java static initializer throws: a `linkable` or `transport`
    /// naming no protocol, which includes an empty `linkable` value.
    pub fn new(config: &Config) -> Result<Self, ConfigError> {
        let names = config.get_names(PAR_PROT)?;
        let mut links = Vec::new();
        let mut transports = Vec::new();
        for name in &names {
            let linkable = format!("{name}.{PAR_LINKABLE}");
            links.push(if config.contains(&linkable) {
                split_non_word(&config.get_string(&linkable)?)
                    .into_iter()
                    .map(|protocol| config.lookup_pid(protocol))
                    .collect::<Result<_, _>>()?
            } else {
                Vec::new()
            });
            let transport = format!("{name}.{PAR_TRANSPORT}");
            transports.push(if config.contains(&transport) {
                config.get_pid(&transport)?
            } else {
                -1
            });
        }
        Ok(FastConfig {
            names,
            links,
            transports,
        })
    }

    pub fn has_linkable(&self, pid: i32) -> bool {
        self.num_linkables(pid) > 0
    }

    pub fn num_linkables(&self, pid: i32) -> usize {
        self.links[pid as usize].len()
    }

    /// The linkables of a protocol, none for an unknown pid.
    pub fn linkables(&self, pid: i32) -> &[i32] {
        self.links.get(pid as usize).map_or(&[], Vec::as_slice)
    }

    pub fn get_linkable_at(&self, pid: i32, link_index: usize) -> Result<i32, ConfigError> {
        self.links[pid as usize]
            .get(link_index)
            .copied()
            .ok_or_else(|| {
                ConfigError::illegal(
                    &self.names[pid as usize],
                    format!(
                        "Protocol {pid} has no {PAR_LINKABLE} parameter with index{link_index}"
                    ),
                )
            })
    }

    #[inline]
    pub fn get_linkable(&self, pid: i32) -> Result<i32, ConfigError> {
        match self.links[pid as usize].first() {
            Some(&linkable) => Ok(linkable),
            None => self.get_linkable_at(pid, 0),
        }
    }

    pub fn has_transport(&self, pid: i32) -> bool {
        self.transports[pid as usize] >= 0
    }

    pub fn get_transport(&self, pid: i32) -> Result<i32, ConfigError> {
        if !self.has_transport(pid) {
            return Err(ConfigError::illegal(
                &self.names[pid as usize],
                format!("Protocol {pid} has no {PAR_TRANSPORT} parameter"),
            ));
        }
        Ok(self.transports[pid as usize])
    }
}
