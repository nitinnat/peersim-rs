use crate::components::vector::{Getter, Setter, VectControl};
use crate::error::{SimError, SimResult};
use crate::network::NodeId;
use crate::protocol::{Control, NodeInitializer};
use crate::sim::{Sim, SimRng};
use peersim_javafmt::JavaDouble;

/// `peersim.vector.Normalizer`: scales the values so that they add up to `l1`.
pub struct Normalizer<R: SimRng> {
    base: VectControl<R>,
    l1: f64,
}

impl<R: SimRng> Normalizer<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        let mut base = VectControl::new(prefix);
        let l1 = sim.config.get_double_or(&format!("{prefix}.l1"), 1.0)?;
        let setter = base.setter.get_type(sim)?;
        if setter.is_integer() {
            return Err(SimError::illegal_parameter(
                format!("{prefix}.setter"),
                format!("setter value must be floating point, instead of {setter}"),
            ));
        }
        let getter = base.getter.get_type(sim)?;
        if setter != getter {
            return Err(SimError::illegal_parameter(
                format!("{prefix}.getter"),
                format!(
                    "getter and setter must have the same numeric type, \
                     but we have {setter} and {getter}"
                ),
            ));
        }
        Ok(Normalizer { base, l1 })
    }
}

impl<R: SimRng> Control<R> for Normalizer<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let mut sum = 0.0;
        for &node in sim.network.nodes() {
            sum += self.base.getter.get_double(sim, node)?;
        }
        if sum == 0.0 {
            return Err(SimError::runtime("Attempted to normalize all zero vector."));
        }
        let factor = self.l1 / sum;
        for i in 0..sim.network.size() {
            let node = sim.network.get(i);
            let value = self.base.getter.get_double(sim, node)? * factor;
            self.base.setter.set_double(sim, node, value)?;
        }
        Ok(false)
    }
}

/// `peersim.vector.VectCopy`: sets the values to those a getter of the `source` protocol
/// returns.
pub struct VectCopy<R: SimRng> {
    setter: Setter<R>,
    source: Getter<R>,
}

impl<R: SimRng> VectCopy<R> {
    pub fn new(prefix: &str) -> Self {
        VectCopy {
            setter: VectControl::new(prefix).setter,
            source: Getter::new(prefix, "source", "getter"),
        }
    }
}

impl<R: SimRng> NodeInitializer<R> for VectCopy<R> {
    fn initialize(&mut self, node: NodeId, sim: &mut Sim<R>) -> SimResult<()> {
        match self.source.get_if_supported(sim, node)? {
            Some(value) => self.setter.set_number(sim, node, value),
            None => Ok(()),
        }
    }
}

impl<R: SimRng> Control<R> for VectCopy<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        for i in 0..sim.network.size() {
            self.initialize(sim.network.get(i), sim)?;
        }
        Ok(false)
    }
}

/// `peersim.vector.VectAngle`: prints the cosine of the angle of two vectors, their
/// Euclidean norms and the angle.
pub struct VectAngle<R: SimRng> {
    name: String,
    getter1: Getter<R>,
    getter2: Getter<R>,
}

impl<R: SimRng> VectAngle<R> {
    pub fn new(prefix: &str) -> Self {
        VectAngle {
            name: prefix.to_string(),
            getter1: Getter::new(prefix, "protocol1", "getter1"),
            getter2: Getter::new(prefix, "protocol2", "getter2"),
        }
    }
}

impl<R: SimRng> Control<R> for VectAngle<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let (mut sqrsum1, mut sqrsum2, mut prod) = (0.0, 0.0, 0.0);
        for &node in sim.network.nodes() {
            let v1 = self.getter1.get(sim, node)?.double_value();
            let v2 = self.getter2.get(sim, node)?.double_value();
            sqrsum1 += v1 * v1;
            sqrsum2 += v2 * v2;
            prod += v2 * v1;
        }
        let cos = (prod / sqrsum1.sqrt() / sqrsum2.sqrt()).clamp(-1.0, 1.0);
        let (norm1, norm2) = (sqrsum1.sqrt(), sqrsum2.sqrt());
        let angle = peersim_javamath::acos(cos);
        sim.println(format_args!(
            "{}: {} {} {} {}",
            self.name,
            JavaDouble(cos),
            JavaDouble(norm1),
            JavaDouble(norm2),
            JavaDouble(angle)
        ));
        sim.report(
            &self.name,
            [
                ("cosine", cos.into()),
                ("norm1", norm1.into()),
                ("norm2", norm2.into()),
                ("angle", angle.into()),
            ],
        );
        Ok(false)
    }
}

/// `peersim.vector.InitVectFromFile`: sets the values to the first tokens of the lines of
/// a file.
pub struct InitVectFromFile<R: SimRng> {
    setter: Setter<R>,
    file: String,
}

impl<R: SimRng> InitVectFromFile<R> {
    pub fn new(prefix: &str, sim: &Sim<R>) -> SimResult<Self> {
        Ok(InitVectFromFile {
            setter: VectControl::new(prefix).setter,
            file: sim.config.get_string(&format!("{prefix}.file"))?,
        })
    }
}

fn number_format(token: &str) -> SimError {
    SimError::java(
        "java.lang.NumberFormatException",
        format!("For input string: \"{token}\""),
    )
}

impl<R: SimRng> Control<R> for InitVectFromFile<R> {
    fn execute(&mut self, sim: &mut Sim<R>) -> SimResult<bool> {
        let bytes = std::fs::read(&self.file).map_err(|e| {
            let reason = e.to_string();
            let reason = reason.split(" (os error").next().unwrap_or_default();
            SimError::runtime(format!(
                "Unable to read file: java.io.FileNotFoundException: {} ({reason})",
                self.file
            ))
        })?;
        let text = String::from_utf8_lossy(&bytes);
        let size = sim.network.size();
        let mut i = 0;
        for line in text.split(['\n', '\r']) {
            if i >= size {
                break;
            }
            if line.starts_with('#') {
                continue;
            }
            let Some(token) = line.split([' ', '\t', '\x0C']).find(|t| !t.is_empty()) else {
                continue;
            };
            let node = sim.network.get(i);
            if self.setter.is_integer(sim)? {
                let value = token.parse().map_err(|_| number_format(token))?;
                self.setter.set_long(sim, node, value)?;
            } else {
                let value = peersim_javafmt::parse_double(token).map_err(|_| number_format(token))?;
                self.setter.set_double(sim, node, value)?;
            }
            i += 1;
        }
        if i < size {
            return Err(SimError::runtime(format!(
                "Too few values in file '{}' (only {i}); we need {size}.",
                self.file
            )));
        }
        Ok(false)
    }
}
