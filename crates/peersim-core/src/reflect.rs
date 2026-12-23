//! What the Java original does through reflection: calling a method of a protocol class
//! that a configuration names (`getter`, `setter` and `method` parameters).
//!
//! A protocol lists the public methods of its Java class in [`Protocol::methods`]. The
//! lookups here apply the rules of `GetterSetterFinder` and `MethodInvoker` to that list
//! and report what Java's `NoSuchMethodException` would say.

use crate::error::{SimError, SimResult};
use crate::network::{Network, NodeId};
use crate::protocol::{Num, Protocol};
use crate::sim::SimRng;
use std::any::Any;
use std::fmt;

/// A parameter or return type of a method, as far as the lookup rules tell types apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JavaType {
    Int,
    Long,
    Float,
    Double,
    Boolean,
    Void,
    /// Any reference type.
    Object,
}

impl JavaType {
    pub fn is_integer(self) -> bool {
        matches!(self, JavaType::Int | JavaType::Long)
    }

    pub fn is_floating(self) -> bool {
        matches!(self, JavaType::Float | JavaType::Double)
    }
}

/// `Class.toString`.
impl fmt::Display for JavaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            JavaType::Int => "int",
            JavaType::Long => "long",
            JavaType::Float => "float",
            JavaType::Double => "double",
            JavaType::Boolean => "boolean",
            JavaType::Void => "void",
            JavaType::Object => "class java.lang.Object",
        })
    }
}

/// A Rust type a getter may return.
pub trait JavaValue: 'static {
    const TYPE: JavaType;
    /// The boxed result of `Method.invoke`; a boolean becomes 1 or 0, as in `Getter.get`.
    fn to_num(self) -> Num;
}

/// A Rust type a setter may take.
pub trait JavaNum: JavaValue {
    /// The Java cast of the `long` or `double` a `Setter` is given to this type.
    fn from_num(value: Num) -> Self;
}

macro_rules! java_num {
    ($($t:ty, $variant:ident, $narrow:ident;)*) => {$(
        impl JavaValue for $t {
            const TYPE: JavaType = JavaType::$variant;
            fn to_num(self) -> Num {
                Num::$variant(self)
            }
        }
        impl JavaNum for $t {
            fn from_num(value: Num) -> Self {
                value.$narrow() as $t
            }
        }
    )*};
}

java_num! {
    i32, Int, long_value;
    i64, Long, long_value;
    f32, Float, double_value;
    f64, Double, double_value;
}

impl JavaValue for bool {
    const TYPE: JavaType = JavaType::Boolean;
    fn to_num(self) -> Num {
        Num::Int(self.into())
    }
}

pub type GetFn<R> = Box<dyn Fn(&dyn Protocol<R>, NodeId, &Network) -> SimResult<Num>>;
pub type SetFn<R> = Box<dyn Fn(&mut dyn Protocol<R>, NodeId, Num)>;
pub type RunFn<R> = Box<dyn Fn(&mut dyn Protocol<R>, NodeId) -> SimResult<()>>;

/// What calling a method does, for the three shapes a configuration can call.
pub enum Body<R: SimRng> {
    /// No arguments, a numeric or boolean result.
    Get(GetFn<R>),
    /// One numeric argument, no result.
    Set(SetFn<R>),
    /// No arguments, no result.
    Run(RunFn<R>),
    /// Any other signature: the method can be found, and rejected, but not called.
    None,
}

/// One public method of a protocol's Java class.
pub struct Method<R: SimRng> {
    pub name: &'static str,
    pub params: Vec<JavaType>,
    pub ret: JavaType,
    pub body: Body<R>,
}

fn this<R: SimRng, P: Protocol<R>>(protocol: &dyn Protocol<R>) -> &P {
    (protocol as &dyn Any)
        .downcast_ref()
        .expect("a method is called on the class that listed it")
}

fn this_mut<R: SimRng, P: Protocol<R>>(protocol: &mut dyn Protocol<R>) -> &mut P {
    (protocol as &mut dyn Any)
        .downcast_mut()
        .expect("a method is called on the class that listed it")
}

impl<R: SimRng> Method<R> {
    /// `T name()`, reading the state of one node.
    pub fn getter<P: Protocol<R>, T: JavaValue>(
        name: &'static str,
        get: impl Fn(&P, NodeId) -> T + 'static,
    ) -> Self {
        Method {
            name,
            params: Vec::new(),
            ret: T::TYPE,
            body: Body::Get(Box::new(move |p, node, _| Ok(get(this(p), node).to_num()))),
        }
    }

    /// `void name(T)`, writing the state of one node.
    pub fn setter<P: Protocol<R>, T: JavaNum>(
        name: &'static str,
        set: impl Fn(&mut P, NodeId, T) + 'static,
    ) -> Self {
        Method {
            name,
            params: vec![T::TYPE],
            ret: JavaType::Void,
            body: Body::Set(Box::new(move |p, node, value| {
                set(this_mut(p), node, T::from_num(value))
            })),
        }
    }

    /// `void name()`, acting on one node.
    pub fn action<P: Protocol<R>>(
        name: &'static str,
        run: impl Fn(&mut P, NodeId) + 'static,
    ) -> Self {
        Method {
            name,
            params: Vec::new(),
            ret: JavaType::Void,
            body: Body::Run(Box::new(move |p, node| {
                run(this_mut(p), node);
                Ok(())
            })),
        }
    }

    /// A method no configuration can call. Listing it keeps the lookup errors exact.
    pub fn declared(name: &'static str, params: &[JavaType], ret: JavaType) -> Self {
        Method {
            name,
            params: params.to_vec(),
            ret,
            body: Body::None,
        }
    }

    /// The public methods of `java.lang.Object` and `Protocol.clone`, which every protocol
    /// class has, and those of the `SingleValue` and `Linkable` interfaces if `protocol`
    /// implements them. A protocol with more public methods starts its list from this.
    pub fn inherited(protocol: &(impl Protocol<R> + ?Sized)) -> Vec<Self> {
        use JavaType::{Boolean, Int, Long, Object, Void};
        let monitor = |name| Method {
            name,
            params: Vec::new(),
            ret: Void,
            body: Body::Run(Box::new(|_, _| {
                Err(SimError::java(
                    "java.lang.IllegalMonitorStateException",
                    "current thread is not owner",
                ))
            })),
        };
        let mut methods = vec![
            Method::declared("getClass", &[], Object),
            Method {
                name: "hashCode",
                params: Vec::new(),
                ret: Int,
                body: Body::Get(Box::new(|_, _, _| {
                    Err(SimError::Unsupported(
                        "the identity hashCode of a protocol".into(),
                    ))
                })),
            },
            Method::declared("equals", &[Object], Boolean),
            Method::declared("toString", &[], Object),
            monitor("notify"),
            monitor("notifyAll"),
            monitor("wait"),
            Method::declared("wait", &[Long], Void),
            Method::declared("wait", &[Long, Int], Void),
            Method::declared("clone", &[], Object),
        ];
        if protocol.single_value().is_some() {
            methods.push(Method {
                name: "getValue",
                params: Vec::new(),
                ret: JavaType::Double,
                body: Body::Get(Box::new(|p, node, _| {
                    Ok(Num::Double(
                        p.single_value().map_or(f64::NAN, |v| v.value(node)),
                    ))
                })),
            });
            methods.push(Method {
                name: "setValue",
                params: vec![JavaType::Double],
                ret: Void,
                body: Body::Set(Box::new(|p, node, value| {
                    if let Some(v) = p.single_value_mut() {
                        v.set_value(node, value.double_value());
                    }
                })),
            });
        }
        if protocol.linkable().is_some() {
            methods.push(Method {
                name: "degree",
                params: Vec::new(),
                ret: Int,
                body: Body::Get(Box::new(|p, node, network| {
                    Ok(Num::Int(
                        p.linkable().map_or(0, |l| l.degree(node, network)) as i32,
                    ))
                })),
            });
            methods.push(Method {
                name: "pack",
                params: Vec::new(),
                ret: Void,
                body: Body::Run(Box::new(|p, node| {
                    if let Some(l) = p.linkable_mut() {
                        l.pack(node);
                    }
                    Ok(())
                })),
            });
            methods.push(Method {
                name: "onKill",
                params: Vec::new(),
                ret: Void,
                body: Body::Run(Box::new(|p, node| {
                    p.on_kill(node);
                    Ok(())
                })),
            });
            methods.push(Method::declared("getNeighbor", &[Int], Object));
            methods.push(Method::declared("addNeighbor", &[Object], Boolean));
            methods.push(Method::declared("contains", &[Object], Boolean));
        }
        methods
    }
}

/// The one method called `name`, as both finders of `GetterSetterFinder` start out.
fn only<R: SimRng>(
    protocol: &dyn Protocol<R>,
    name: &str,
    role: &str,
) -> Result<Method<R>, String> {
    let class = protocol.java_class();
    let mut named = protocol.methods().into_iter().filter(|m| m.name == name);
    match (named.next(), named.next()) {
        (None, _) => Err(format!(
            "No {role} method for method {name} in class {class}"
        )),
        (Some(method), None) => Ok(method),
        _ => Err(format!(
            "Multiple {role} for method {name} in class {class}"
        )),
    }
}

/// `GetterSetterFinder.getGetterMethod` and `getGetterType`. `Err` is the message of the
/// `NoSuchMethodException`.
pub fn find_getter<R: SimRng>(
    protocol: &dyn Protocol<R>,
    name: &str,
) -> Result<(JavaType, GetFn<R>), String> {
    let class = protocol.java_class();
    let method = only(protocol, name, "getter")?;
    if !method.params.is_empty() {
        return Err(format!(
            "{name} of class {class} is not a valid getter method: its argument list is not empty"
        ));
    }
    match method.body {
        Body::Get(get) => Ok((method.ret, get)),
        _ => Err(format!(
            "{name} of class {class} is not a valid getter method: \
             it should have a return type of int, long, short or double"
        )),
    }
}

/// `GetterSetterFinder.getSetterMethod` and `getSetterType`.
pub fn find_setter<R: SimRng>(
    protocol: &dyn Protocol<R>,
    name: &str,
) -> Result<(JavaType, SetFn<R>), String> {
    let class = protocol.java_class();
    let method = only(protocol, name, "setter")?;
    let numeric = matches!(method.params[..], [t] if t.is_integer() || t.is_floating());
    match method.body {
        Body::Set(set) => Ok((method.params[0], set)),
        _ if !numeric => Err(format!(
            "{name} of class {class} is not a valid setter method: \
             it should have exactly one argument of type int, long, short or double"
        )),
        _ => Err(format!(
            "{name}  of class {class} is not a valid setter method; it returns a value"
        )),
    }
}

/// `MethodInvoker.getMethod`: a `void name()`.
pub fn find_action<R: SimRng>(protocol: &dyn Protocol<R>, name: &str) -> Result<RunFn<R>, String> {
    protocol
        .methods()
        .into_iter()
        .find_map(|m| match m.body {
            Body::Run(run) if m.name == name => Some(run),
            _ => None,
        })
        .ok_or_else(|| format!("Method {name} in class {}", protocol.java_class()))
}
