//! A small Java bytecode interpreter: enough of the JVM to run the client jar's model code (LayerDefinitions and
//! the model classes it calls) on the player's device. Classes come from the jar as it is; the Java library they
//! lean on (java.util, Guava, fastutil, JOML) and a few game classes that would pull in the whole game (Identifier,
//! Direction, parts of Util) are done natively in `natives.rs`.
use crate::class::{ACC_ABSTRACT, ACC_STATIC, Class, Cp, Method, arg_kinds, return_kind};
use crate::jar::Jar;
use crate::natives::{self, Nat};
use std::collections::HashMap;
use std::rc::Rc;

/// A value: int (and boolean, byte, char, short), long, float, double, a reference into the heap, or null.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum V {
    I(i32),
    J(i64),
    F(f32),
    D(f64),
    R(u32),
    N,
}

impl V {
    pub fn i(self) -> Result<i32, Thrown> {
        match self {
            V::I(v) => Ok(v),
            other => Err(fatal(format!("expected an int, got {other:?}"))),
        }
    }
    pub fn j(self) -> Result<i64, Thrown> {
        match self {
            V::J(v) => Ok(v),
            other => Err(fatal(format!("expected a long, got {other:?}"))),
        }
    }
    pub fn f(self) -> Result<f32, Thrown> {
        match self {
            V::F(v) => Ok(v),
            other => Err(fatal(format!("expected a float, got {other:?}"))),
        }
    }
    pub fn d(self) -> Result<f64, Thrown> {
        match self {
            V::D(v) => Ok(v),
            other => Err(fatal(format!("expected a double, got {other:?}"))),
        }
    }
    fn wide(self) -> bool {
        matches!(self, V::J(_) | V::D(_))
    }
}

pub enum Obj {
    /// An object of a class from the jar (or a library exception), with its fields by name.
    Inst {
        class: Rc<str>,
        fields: HashMap<Rc<str>, V>,
    },
    Arr(Vec<V>),
    Str(Rc<str>),
    /// A library object, done natively.
    Nat(Nat),
    /// `new` of a library class, before its constructor has run.
    Blank(Rc<str>),
}

/// Why a call did not return: a Java exception (which the code may catch), or a fault in the interpreter.
#[derive(Debug)]
pub enum Thrown {
    Java(V),
    Fatal(String),
}

pub fn fatal(message: impl Into<String>) -> Thrown {
    Thrown::Fatal(message.into())
}

pub type Res<T> = Result<T, Thrown>;

/// Bytecodes run before the interpreter gives up (a loop that never ends is a bug here, not in the jar).
const BUDGET: u64 = 3_000_000_000;

pub struct Vm<'a> {
    jar: Jar<'a>,
    classes: HashMap<Rc<str>, Option<Rc<Class>>>,
    statics: HashMap<Rc<str>, HashMap<Rc<str>, V>>,
    initialized: HashMap<Rc<str>, ()>,
    pub heap: Vec<Obj>,
    literals: HashMap<Rc<str>, u32>,
    /// Native enum constants (Direction, Direction.Axis): one object each, so `==` works as in Java.
    pub enums: HashMap<(Rc<str>, i32), V>,
    steps: u64,
    /// The methods the last Java exception passed through, innermost first (for reports).
    pub trace: Vec<String>,
    /// How many bytecode steps a run may take (the models need far fewer than the bootstrap).
    pub budget: u64,
}

fn default_of(desc: &str) -> V {
    match desc.as_bytes().first() {
        Some(b'J') => V::J(0),
        Some(b'F') => V::F(0.0),
        Some(b'D') => V::D(0.0),
        Some(b'L' | b'[') => V::N,
        _ => V::I(0),
    }
}

/// Library exception classes, each with its parent, for `catch` and `instanceof`.
const LIBRARY_THROWABLES: &[(&str, &str)] = &[
    ("java/lang/LinkageError", "java/lang/Error"),
    ("java/lang/NoClassDefFoundError", "java/lang/LinkageError"),
    (
        "java/lang/ExceptionInInitializerError",
        "java/lang/LinkageError",
    ),
    ("java/lang/UnsatisfiedLinkError", "java/lang/LinkageError"),
    ("java/lang/AssertionError", "java/lang/Error"),
    (
        "java/lang/ReflectiveOperationException",
        "java/lang/Exception",
    ),
    (
        "java/lang/ClassNotFoundException",
        "java/lang/ReflectiveOperationException",
    ),
    (
        "java/lang/NoSuchFieldException",
        "java/lang/ReflectiveOperationException",
    ),
    (
        "java/lang/NoSuchMethodException",
        "java/lang/ReflectiveOperationException",
    ),
    ("java/lang/SecurityException", "java/lang/RuntimeException"),
    ("java/lang/ClassCastException", "java/lang/RuntimeException"),
    (
        "java/lang/ArithmeticException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/IndexOutOfBoundsException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/ArrayIndexOutOfBoundsException",
        "java/lang/IndexOutOfBoundsException",
    ),
    (
        "java/lang/NumberFormatException",
        "java/lang/IllegalArgumentException",
    ),
    (
        "java/util/NoSuchElementException",
        "java/lang/RuntimeException",
    ),
    (
        "java/util/ConcurrentModificationException",
        "java/lang/RuntimeException",
    ),
    ("java/lang/Exception", "java/lang/Throwable"),
    ("java/lang/Error", "java/lang/Throwable"),
    ("java/lang/RuntimeException", "java/lang/Exception"),
    (
        "java/lang/IllegalArgumentException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/IllegalStateException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/NullPointerException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/UnsupportedOperationException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/ArithmeticException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/IndexOutOfBoundsException",
        "java/lang/RuntimeException",
    ),
    (
        "java/lang/ArrayIndexOutOfBoundsException",
        "java/lang/IndexOutOfBoundsException",
    ),
    ("java/lang/ClassCastException", "java/lang/RuntimeException"),
    (
        "java/util/NoSuchElementException",
        "java/lang/RuntimeException",
    ),
];

impl<'a> Vm<'a> {
    pub fn new(jar: Jar<'a>) -> Self {
        Self {
            jar,
            classes: HashMap::new(),
            statics: HashMap::new(),
            initialized: HashMap::new(),
            heap: Vec::with_capacity(1 << 16),
            literals: HashMap::new(),
            enums: HashMap::new(),
            steps: 0,
            trace: Vec::new(),
            budget: BUDGET,
        }
    }

    /// Bytecode steps run so far.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    // ---- the heap ----------------------------------------------------------------------------------------

    pub fn alloc(&mut self, obj: Obj) -> V {
        self.heap.push(obj);
        V::R((self.heap.len() - 1) as u32)
    }

    pub fn obj(&self, v: V) -> Res<&Obj> {
        match v {
            V::R(r) => Ok(&self.heap[r as usize]),
            V::N => Err(self.npe_fatal()),
            other => Err(fatal(format!("expected a reference, got {other:?}"))),
        }
    }

    pub fn obj_mut(&mut self, v: V) -> Res<&mut Obj> {
        match v {
            V::R(r) => Ok(&mut self.heap[r as usize]),
            V::N => Err(fatal("null where an object was needed")),
            other => Err(fatal(format!("expected a reference, got {other:?}"))),
        }
    }

    fn npe_fatal(&self) -> Thrown {
        fatal("null where an object was needed")
    }

    pub fn string(&mut self, text: &str) -> V {
        self.alloc(Obj::Str(text.into()))
    }

    pub fn literal(&mut self, text: &Rc<str>) -> V {
        if let Some(&r) = self.literals.get(text) {
            return V::R(r);
        }
        let v = self.alloc(Obj::Str(text.clone()));
        if let V::R(r) = v {
            self.literals.insert(text.clone(), r);
        }
        v
    }

    /// The text of a String value.
    pub fn str_of(&self, v: V) -> Res<Rc<str>> {
        match self.obj(v)? {
            Obj::Str(s) => Ok(s.clone()),
            _ => Err(fatal("expected a String")),
        }
    }

    pub fn field(&self, obj: V, name: &str) -> Res<V> {
        match self.obj(obj)? {
            Obj::Inst { fields, class } => fields
                .get(name)
                .copied()
                .ok_or_else(|| fatal(format!("{class} has no field {name}"))),
            Obj::Nat(nat) => natives::get_field(nat, name),
            _ => Err(fatal(format!("no field {name} on this object"))),
        }
    }

    /// A Java exception of a library class, thrown.
    pub fn throw(&mut self, class: &str, message: &str) -> Thrown {
        self.trace.clear();
        let text = self.string(message);
        let mut fields = HashMap::new();
        fields.insert(Rc::from("detailMessage"), text);
        Thrown::Java(self.alloc(Obj::Inst {
            class: class.into(),
            fields,
        }))
    }

    // ---- classes -----------------------------------------------------------------------------------------

    pub fn class(&mut self, name: &str) -> Res<Option<Rc<Class>>> {
        if let Some(found) = self.classes.get(name) {
            return Ok(found.clone());
        }
        let loaded = if natives::is_native_class(name) {
            None
        } else {
            match self.jar.read(&format!("{name}.class")) {
                Some(bytes) => Some(Rc::new(
                    Class::parse(&bytes.map_err(fatal)?)
                        .map_err(|e| fatal(format!("{name}: {e}")))?,
                )),
                None => None,
            }
        };
        self.classes.insert(name.into(), loaded.clone());
        Ok(loaded)
    }

    /// Runs a jar class's static initializer once (its superclass's first), as the JVM does on first use.
    pub fn init(&mut self, name: &str) -> Res<()> {
        if self.initialized.contains_key(name) {
            return Ok(());
        }
        self.initialized.insert(name.into(), ());
        let Some(class) = self.class(name)? else {
            return Ok(());
        };
        if let Some(sup) = class.super_name.clone() {
            self.init(&sup)?;
        }
        let mut statics = HashMap::new();
        for field in class.fields.iter().filter(|f| f.access & ACC_STATIC != 0) {
            let value = match field.constant.map(|i| class.cp[usize::from(i)].clone()) {
                Some(Cp::Int(v)) => V::I(v),
                Some(Cp::Float(v)) => V::F(v),
                Some(Cp::Long(v)) => V::J(v),
                Some(Cp::Double(v)) => V::D(v),
                Some(Cp::Str(s)) => {
                    let text = class.utf8(s).map_err(fatal)?;
                    self.literal(&text)
                }
                _ => default_of(&field.desc),
            };
            statics.insert(field.name.clone(), value);
        }
        self.statics.insert(name.into(), statics);
        if let Some(clinit) = class.method("<clinit>", "()V") {
            if let Some(code) = clinit.code.clone() {
                self.run(&class, &code, Vec::new()).map_err(|e| match e {
                    Thrown::Fatal(m) => fatal(format!("{name}.<clinit>: {m}")),
                    java => java,
                })?;
            }
        }
        Ok(())
    }

    /// Whether class `name` is `target` or below it (classes from the jar, then library exceptions).
    pub fn is_a(&mut self, name: &str, target: &str) -> Res<bool> {
        if name == target || target == "java/lang/Object" {
            return Ok(true);
        }
        if let Some(class) = self.class(name)? {
            if let Some(sup) = &class.super_name {
                if self.is_a(sup, target)? {
                    return Ok(true);
                }
            }
            for interface in class.interfaces.clone() {
                if self.is_a(&interface, target)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        let mut at = name;
        while let Some(&(_, parent)) = LIBRARY_THROWABLES.iter().find(|(c, _)| *c == at) {
            if parent == target {
                return Ok(true);
            }
            at = parent;
        }
        Ok(false)
    }

    /// The class that declares static field `name`, searching `owner` and above.
    fn static_owner(&mut self, owner: &str, name: &str) -> Res<Option<Rc<str>>> {
        let Some(class) = self.class(owner)? else {
            return Ok(None);
        };
        if class
            .fields
            .iter()
            .any(|f| &*f.name == name && f.access & ACC_STATIC != 0)
        {
            return Ok(Some(class.name.clone()));
        }
        for interface in class.interfaces.clone() {
            if let Some(found) = self.static_owner(&interface, name)? {
                return Ok(Some(found));
            }
        }
        match class.super_name.clone() {
            Some(sup) => self.static_owner(&sup, name),
            None => Ok(None),
        }
    }

    pub fn get_static(&mut self, owner: &str, name: &str) -> Res<V> {
        match self.static_owner(owner, name)? {
            Some(declaring) => {
                self.init(&declaring)?;
                Ok(self.statics[&*declaring][name])
            }
            None => natives::get_static(self, owner, name),
        }
    }

    fn put_static(&mut self, owner: &str, name: &str, value: V) -> Res<()> {
        let declaring = self
            .static_owner(owner, name)?
            .ok_or_else(|| fatal(format!("no static {owner}.{name}")))?;
        self.init(&declaring)?;
        self.statics
            .get_mut(&*declaring)
            .expect("initialized")
            .insert(name.into(), value);
        Ok(())
    }

    /// A new object of a jar class, every instance field at its default.
    pub fn new_instance(&mut self, name: &str) -> Res<V> {
        self.init(name)?;
        let mut fields = HashMap::new();
        let mut at = Some(Rc::<str>::from(name));
        while let Some(class_name) = at {
            match self.class(&class_name)? {
                Some(class) => {
                    for field in class.fields.iter().filter(|f| f.access & ACC_STATIC == 0) {
                        fields
                            .entry(field.name.clone())
                            .or_insert_with(|| default_of(&field.desc));
                    }
                    at = class.super_name.clone();
                }
                None => at = None,
            }
        }
        Ok(self.alloc(Obj::Inst {
            class: name.into(),
            fields,
        }))
    }

    /// The method a virtual call to `name desc` reaches on class `start`: up the superclasses, then the interfaces'
    /// default methods.
    pub fn find_virtual(
        &mut self,
        start: &str,
        name: &str,
        desc: &str,
    ) -> Res<Option<(Rc<Class>, usize)>> {
        let mut at = Some(Rc::<str>::from(start));
        let mut interfaces = Vec::new();
        while let Some(class_name) = at {
            let Some(class) = self.class(&class_name)? else {
                break;
            };
            if let Some(i) = class.methods.iter().position(|m| {
                &*m.name == name && &*m.desc == desc && m.access & (ACC_ABSTRACT | ACC_STATIC) == 0
            }) {
                return Ok(Some((class, i)));
            }
            interfaces.extend(class.interfaces.iter().cloned());
            at = class.super_name.clone();
        }
        while let Some(interface) = interfaces.pop() {
            let Some(class) = self.class(&interface)? else {
                continue;
            };
            if let Some(i) = class.methods.iter().position(|m| {
                &*m.name == name && &*m.desc == desc && m.access & (ACC_ABSTRACT | ACC_STATIC) == 0
            }) {
                return Ok(Some((class, i)));
            }
            interfaces.extend(class.interfaces.iter().cloned());
        }
        Ok(None)
    }

    /// A static method of `owner` or a class above it.
    fn find_static(
        &mut self,
        owner: &str,
        name: &str,
        desc: &str,
    ) -> Res<Option<(Rc<Class>, usize)>> {
        let mut at = Some(Rc::<str>::from(owner));
        while let Some(class_name) = at {
            let Some(class) = self.class(&class_name)? else {
                return Ok(None);
            };
            if let Some(i) = class
                .methods
                .iter()
                .position(|m| &*m.name == name && &*m.desc == desc)
            {
                return Ok(Some((class, i)));
            }
            at = class.super_name.clone();
        }
        Ok(None)
    }

    /// Runs `method` of `class` with `args` (the receiver first for an instance method).
    pub fn call(&mut self, class: &Rc<Class>, method: &Method, args: Vec<V>) -> Res<V> {
        let code = method.code.clone().ok_or_else(|| {
            fatal(format!(
                "{}.{}{} has no code (abstract or native)",
                class.name, method.name, method.desc
            ))
        })?;
        let result = self.run(class, &code, args);
        if let Err(Thrown::Java(_)) = &result {
            if self.trace.len() < 60 {
                self.trace.push(format!("{}.{}", class.name, method.name));
            }
        }
        result.map_err(|e| match e {
            Thrown::Fatal(m) if !m.contains(" <- ") => {
                fatal(format!("{m} <- {}.{}", class.name, method.name))
            }
            Thrown::Fatal(m) => fatal(format!("{m} <- {}.{}", class.name, method.name)),
            java => java,
        })
    }

    /// A static call, native or interpreted.
    pub fn invoke_static(&mut self, owner: &str, name: &str, desc: &str, args: Vec<V>) -> Res<V> {
        if let Some(result) = natives::call_static(self, owner, name, desc, &args)? {
            return Ok(result);
        }
        match self.find_static(owner, name, desc)? {
            Some((class, i)) => {
                self.init(&class.name.clone())?;
                let method = &class.methods[i] as *const Method;
                // SAFETY: `class` is an Rc kept alive for the call; its methods are never mutated.
                self.call(&class, unsafe { &*method }, args)
            }
            None if owner.starts_with("jdk/internal/") || owner.starts_with("sun/") => Err(self
                .throw(
                    "java/lang/UnsupportedOperationException",
                    &format!("{owner} is not available"),
                )),
            None => Err(fatal(format!("no static method {owner}.{name}{desc}"))),
        }
    }

    /// A virtual or interface call on `args[0]`, native or interpreted.
    pub fn invoke_virtual(&mut self, owner: &str, name: &str, desc: &str, args: Vec<V>) -> Res<V> {
        let result = self.invoke_virtual_inner(owner, name, desc, args.clone());
        // HORIZON_VM_NULLS=<method>: report calls of that method that answer null (finding where a null comes from).
        if let Ok(V::N) = result {
            if std::env::var("HORIZON_VM_NULLS").is_ok_and(|m| m == name) {
                let who = match self.obj(args[0]) {
                    Ok(Obj::Inst { class, fields }) => {
                        let block = fields.get("owner").copied();
                        let owner_class = block.and_then(|b| match self.obj(b) {
                            Ok(Obj::Inst { class, .. }) => Some(class.to_string()),
                            _ => None,
                        });
                        format!("{class} (owner {owner_class:?})")
                    }
                    _ => "a native object".into(),
                };
                eprintln!("null from {owner}.{name}{desc} on {who}");
            }
        }
        result
    }

    fn invoke_virtual_inner(
        &mut self,
        owner: &str,
        name: &str,
        desc: &str,
        args: Vec<V>,
    ) -> Res<V> {
        let receiver = args[0];
        let class = match self.obj(receiver) {
            Ok(Obj::Inst { class, .. }) => Some(class.clone()),
            Ok(_) => None,
            Err(_) => {
                return Err(
                    self.throw("java/lang/NullPointerException", &format!("{owner}.{name}"))
                );
            }
        };
        if let Some(class_name) = class {
            if let Some((class, i)) = self.find_virtual(&class_name, name, desc)? {
                let method = &class.methods[i] as *const Method;
                // SAFETY: as in invoke_static.
                return self.call(&class, unsafe { &*method }, args);
            }
        }
        natives::call_virtual(self, owner, name, desc, &args)
    }

    /// Calls a functional object (a lambda, or an object of a jar class implementing the interface) with `args`.
    pub fn call_function(&mut self, function: V, method: &str, args: &[V]) -> Res<V> {
        if let Obj::Nat(Nat::Lambda(lambda)) = self.obj(function)? {
            let lambda = lambda.clone();
            return natives::run_lambda(self, &lambda, args);
        }
        let class_name = match self.obj(function)? {
            Obj::Inst { class, .. } => class.clone(),
            // A native object used as a function (Direction.Axis is a Predicate<Direction>).
            Obj::Nat(_) => {
                let mut all = vec![function];
                all.extend_from_slice(args);
                let desc = match method {
                    "test" => "(Ljava/lang/Object;)Z",
                    "get" | "call" => "()Ljava/lang/Object;",
                    "accept" => "(Ljava/lang/Object;)V",
                    _ => "(Ljava/lang/Object;)Ljava/lang/Object;",
                };
                return natives::call_virtual(self, "java/lang/Object", method, desc, &all);
            }
            _ => return Err(fatal(format!("not a function for {method}"))),
        };
        // The one implementation of `method` with this many arguments.
        let mut at = Some(class_name.clone());
        while let Some(name) = at {
            let Some(class) = self.class(&name)? else {
                break;
            };
            if let Some(i) = class
                .methods
                .iter()
                .position(|m| {
                    &*m.name == method
                        && m.access & (ACC_STATIC | ACC_ABSTRACT) == 0
                        && arg_kinds(&m.desc).len() == args.len()
                        && !m.desc.contains("Ljava/lang/Object;)") // a bridge; the typed method is found too
                })
                .or_else(|| {
                    class.methods.iter().position(|m| {
                        &*m.name == method
                            && m.access & (ACC_STATIC | ACC_ABSTRACT) == 0
                            && arg_kinds(&m.desc).len() == args.len()
                    })
                })
            {
                let mut all = vec![function];
                all.extend_from_slice(args);
                let method = &class.methods[i] as *const Method;
                // SAFETY: as in invoke_static.
                return self.call(&class, unsafe { &*method }, all);
            }
            at = class.super_name.clone();
        }
        Err(fatal(format!("{class_name} has no {method}")))
    }

    // ---- the interpreter loop ------------------------------------------------------------------------------

    fn run(&mut self, class: &Rc<Class>, code: &crate::class::Code, args: Vec<V>) -> Res<V> {
        let mut locals = vec![V::N; code.max_locals.max(1) + 2];
        let mut slot = 0;
        for arg in args {
            locals[slot] = arg;
            slot += if arg.wide() { 2 } else { 1 };
        }
        let mut stack: Vec<V> = Vec::with_capacity(16);
        let c: &[u8] = &code.code;
        let mut pc = 0usize;
        macro_rules! pop {
            () => {
                stack.pop().ok_or_else(|| fatal("stack underflow"))?
            };
        }
        macro_rules! u16at {
            ($i:expr) => {
                u16::from_be_bytes([c[$i], c[$i + 1]])
            };
        }
        macro_rules! i16at {
            ($i:expr) => {
                i16::from_be_bytes([c[$i], c[$i + 1]]) as isize
            };
        }
        macro_rules! i32at {
            ($i:expr) => {
                i32::from_be_bytes([c[$i], c[$i + 1], c[$i + 2], c[$i + 3]]) as isize
            };
        }
        macro_rules! jump {
            ($off:expr) => {{
                pc = (pc as isize + $off) as usize;
                continue;
            }};
        }
        loop {
            self.steps += 1;
            if self.steps > self.budget {
                return Err(fatal("the model code ran too long"));
            }
            let op = c[pc];
            // A Java exception from this instruction is caught here, by the method's exception table.
            macro_rules! tryj {
                ($e:expr) => {
                    match $e {
                        Ok(v) => v,
                        Err(Thrown::Java(exc)) => match self.handler(class, code, pc, exc)? {
                            Some(target) => {
                                stack.clear();
                                stack.push(exc);
                                pc = target;
                                continue;
                            }
                            None => return Err(Thrown::Java(exc)),
                        },
                        Err(other) => return Err(other),
                    }
                };
            }
            match op {
                0x00 => pc += 1,
                0x01 => {
                    stack.push(V::N);
                    pc += 1
                }
                0x02..=0x08 => {
                    stack.push(V::I(i32::from(op) - 3));
                    pc += 1
                }
                0x09 | 0x0a => {
                    stack.push(V::J(i64::from(op - 0x09)));
                    pc += 1
                }
                0x0b..=0x0d => {
                    stack.push(V::F(f32::from(op - 0x0b)));
                    pc += 1
                }
                0x0e | 0x0f => {
                    stack.push(V::D(f64::from(op - 0x0e)));
                    pc += 1
                }
                0x10 => {
                    stack.push(V::I(i32::from(c[pc + 1] as i8)));
                    pc += 2
                }
                0x11 => {
                    stack.push(V::I(i32::from(i16::from_be_bytes([c[pc + 1], c[pc + 2]]))));
                    pc += 3
                }
                0x12..=0x14 => {
                    let index = if op == 0x12 {
                        u16::from(c[pc + 1])
                    } else {
                        u16at!(pc + 1)
                    };
                    let value = match class.cp[usize::from(index)].clone() {
                        Cp::Int(v) => V::I(v),
                        Cp::Float(v) => V::F(v),
                        Cp::Long(v) => V::J(v),
                        Cp::Double(v) => V::D(v),
                        Cp::Str(s) => {
                            let text = class.utf8(s).map_err(fatal)?;
                            self.literal(&text)
                        }
                        Cp::Class(n) => {
                            let name = class.utf8(n).map_err(fatal)?;
                            self.alloc(Obj::Nat(Nat::ClassRef(name)))
                        }
                        other => return Err(fatal(format!("ldc of {other:?}"))),
                    };
                    stack.push(value);
                    pc += if op == 0x12 { 2 } else { 3 }
                }
                0x15..=0x19 => {
                    stack.push(locals[usize::from(c[pc + 1])]);
                    pc += 2
                }
                0x1a..=0x2d => {
                    stack.push(locals[usize::from((op - 0x1a) % 4)]);
                    pc += 1
                }
                0x2e..=0x35 => {
                    let index = pop!().i()?;
                    let array = pop!();
                    let value = tryj!(self.array_get(array, index));
                    stack.push(value);
                    pc += 1
                }
                0x36..=0x3a => {
                    locals[usize::from(c[pc + 1])] = pop!();
                    pc += 2
                }
                0x3b..=0x4e => {
                    locals[usize::from((op - 0x3b) % 4)] = pop!();
                    pc += 1
                }
                0x4f..=0x56 => {
                    let value = pop!();
                    let index = pop!().i()?;
                    let array = pop!();
                    let value = match (op, value) {
                        (0x54, V::I(v)) => V::I(i32::from(v as i8)),
                        (0x55, V::I(v)) => V::I(i32::from(v as u16)),
                        (0x56, V::I(v)) => V::I(i32::from(v as i16)),
                        (_, v) => v,
                    };
                    tryj!(self.array_set(array, index, value));
                    pc += 1
                }
                0x57 => {
                    pop!();
                    pc += 1
                }
                0x58 => {
                    let top = pop!();
                    if !top.wide() {
                        pop!();
                    }
                    pc += 1
                }
                0x59 => {
                    let top = *stack.last().ok_or_else(|| fatal("stack underflow"))?;
                    stack.push(top);
                    pc += 1
                }
                0x5a => {
                    let a = pop!();
                    let b = pop!();
                    stack.extend([a, b, a]);
                    pc += 1
                }
                0x5b => {
                    let a = pop!();
                    let b = pop!();
                    if b.wide() {
                        stack.extend([a, b, a]);
                    } else {
                        let c3 = pop!();
                        stack.extend([a, c3, b, a]);
                    }
                    pc += 1
                }
                0x5c => {
                    let a = pop!();
                    if a.wide() {
                        stack.extend([a, a]);
                    } else {
                        let b = pop!();
                        stack.extend([b, a, b, a]);
                    }
                    pc += 1
                }
                0x5d => {
                    let a = pop!();
                    if a.wide() {
                        let b = pop!();
                        stack.extend([a, b, a]);
                    } else {
                        let b = pop!();
                        let c3 = pop!();
                        stack.extend([b, a, c3, b, a]);
                    }
                    pc += 1
                }
                0x5e => {
                    let a = pop!();
                    let b = pop!();
                    match (a.wide(), b.wide()) {
                        (true, true) => stack.extend([a, b, a]),
                        (true, false) => {
                            let c3 = pop!();
                            stack.extend([a, c3, b, a]);
                        }
                        (false, _) => {
                            let c3 = pop!();
                            if c3.wide() {
                                stack.extend([b, a, c3, b, a]);
                            } else {
                                let d = pop!();
                                stack.extend([b, a, d, c3, b, a]);
                            }
                        }
                    }
                    pc += 1
                }
                0x5f => {
                    let a = pop!();
                    let b = pop!();
                    stack.extend([a, b]);
                    pc += 1
                }
                0x60..=0x83 => {
                    let r = pop!();
                    let l = if (0x74..=0x77).contains(&op) {
                        V::N
                    } else {
                        pop!()
                    };
                    stack.push(tryj!(self.arith(op, l, r)));
                    pc += 1
                }
                0x84 => {
                    let i = usize::from(c[pc + 1]);
                    locals[i] = V::I(locals[i].i()?.wrapping_add(i32::from(c[pc + 2] as i8)));
                    pc += 3
                }
                0x85..=0x93 => {
                    let v = pop!();
                    stack.push(convert(op, v)?);
                    pc += 1
                }
                0x94..=0x98 => {
                    let r = pop!();
                    let l = pop!();
                    let result = match (l, r) {
                        (V::J(a), V::J(b)) => a.cmp(&b) as i32,
                        (V::F(a), V::F(b)) => fcmp(f64::from(a), f64::from(b), op == 0x96),
                        (V::D(a), V::D(b)) => fcmp(a, b, op == 0x98),
                        _ => return Err(fatal("bad compare")),
                    };
                    stack.push(V::I(result));
                    pc += 1
                }
                0x99..=0x9e => {
                    let v = pop!().i()?;
                    let taken = match op {
                        0x99 => v == 0,
                        0x9a => v != 0,
                        0x9b => v < 0,
                        0x9c => v >= 0,
                        0x9d => v > 0,
                        _ => v <= 0,
                    };
                    if taken {
                        jump!(i16at!(pc + 1));
                    }
                    pc += 3
                }
                0x9f..=0xa4 => {
                    let b = pop!().i()?;
                    let a = pop!().i()?;
                    let taken = match op {
                        0x9f => a == b,
                        0xa0 => a != b,
                        0xa1 => a < b,
                        0xa2 => a >= b,
                        0xa3 => a > b,
                        _ => a <= b,
                    };
                    if taken {
                        jump!(i16at!(pc + 1));
                    }
                    pc += 3
                }
                0xa5 | 0xa6 => {
                    let b = pop!();
                    let a = pop!();
                    if (a == b) == (op == 0xa5) {
                        jump!(i16at!(pc + 1));
                    }
                    pc += 3
                }
                0xa7 => jump!(i16at!(pc + 1)),
                0xaa => {
                    let base = pc;
                    let at = (pc + 4) & !3;
                    let default = i32at!(at);
                    let low = i32at!(at + 4);
                    let high = i32at!(at + 8);
                    let key = pop!().i()? as isize;
                    let offset = if key < low || key > high {
                        default
                    } else {
                        i32at!(at + 12 + 4 * (key - low) as usize)
                    };
                    pc = (base as isize + offset) as usize;
                }
                0xab => {
                    let base = pc;
                    let at = (pc + 4) & !3;
                    let default = i32at!(at);
                    let pairs = i32at!(at + 4) as usize;
                    let key = pop!().i()? as isize;
                    let mut offset = default;
                    for p in 0..pairs {
                        if i32at!(at + 8 + 8 * p) == key {
                            offset = i32at!(at + 12 + 8 * p);
                            break;
                        }
                    }
                    pc = (base as isize + offset) as usize;
                }
                0xac..=0xb0 => return Ok(pop!()),
                0xb1 => return Ok(V::N),
                0xb2 => {
                    let (owner, name, _) = class.member(u16at!(pc + 1)).map_err(fatal)?;
                    let value = tryj!(self.get_static(&owner, &name));
                    stack.push(value);
                    pc += 3
                }
                0xb3 => {
                    let (owner, name, _) = class.member(u16at!(pc + 1)).map_err(fatal)?;
                    let value = pop!();
                    tryj!(self.put_static(&owner, &name, value));
                    pc += 3
                }
                0xb4 => {
                    let (_, name, _) = class.member(u16at!(pc + 1)).map_err(fatal)?;
                    let obj = pop!();
                    if obj == V::N {
                        tryj!(Err::<(), Thrown>(
                            self.throw("java/lang/NullPointerException", &name)
                        ));
                    }
                    stack.push(self.field(obj, &name)?);
                    pc += 3
                }
                0xb5 => {
                    let (_, name, _) = class.member(u16at!(pc + 1)).map_err(fatal)?;
                    let value = pop!();
                    let obj = pop!();
                    match self.obj_mut(obj)? {
                        Obj::Inst { fields, .. } => {
                            fields.insert(name, value);
                        }
                        Obj::Nat(nat) => natives::set_field(nat, &name, value)?,
                        _ => return Err(fatal(format!("putfield {name} on a non-object"))),
                    }
                    pc += 3
                }
                0xb6..=0xb9 => {
                    let (owner, name, desc) = class.member(u16at!(pc + 1)).map_err(fatal)?;
                    let count = arg_kinds(&desc).len() + usize::from(op != 0xb8);
                    if stack.len() < count {
                        return Err(fatal("stack underflow at a call"));
                    }
                    let args = stack.split_off(stack.len() - count);
                    let value = tryj!(match op {
                        0xb8 => self.invoke_static(&owner, &name, &desc, args),
                        0xb7 => self.invoke_special(&owner, &name, &desc, args),
                        _ => self.invoke_virtual(&owner, &name, &desc, args),
                    });
                    if return_kind(&desc) != b'V' {
                        stack.push(value);
                    }
                    pc += if op == 0xb9 { 5 } else { 3 }
                }
                0xba => {
                    let index = u16at!(pc + 1);
                    let (bootstrap, name, desc) = match &class.cp[usize::from(index)] {
                        Cp::Dynamic(b, nt) => {
                            let (n, d) = class.name_type(*nt).map_err(fatal)?;
                            (*b, n, d)
                        }
                        _ => return Err(fatal("invokedynamic without a call site")),
                    };
                    let count = arg_kinds(&desc).len();
                    let args = stack.split_off(stack.len() - count);
                    let value = tryj!(natives::invoke_dynamic(
                        self, class, bootstrap, &name, &desc, args
                    ));
                    if return_kind(&desc) != b'V' {
                        stack.push(value);
                    }
                    pc += 5
                }
                0xbb => {
                    let name = class.class_name(u16at!(pc + 1)).map_err(fatal)?;
                    let obj = if tryj!(self.class(&name)).is_some() {
                        tryj!(self.new_instance(&name))
                    } else {
                        self.alloc(Obj::Blank(name))
                    };
                    stack.push(obj);
                    pc += 3
                }
                0xbc => {
                    let len = pop!().i()?;
                    if len < 0 {
                        tryj!(Err::<(), Thrown>(
                            self.throw("java/lang/NegativeArraySizeException", "")
                        ));
                    }
                    let zero = match c[pc + 1] {
                        6 => V::F(0.0),
                        7 => V::D(0.0),
                        11 => V::J(0),
                        _ => V::I(0),
                    };
                    stack.push(self.alloc(Obj::Arr(vec![zero; len as usize])));
                    pc += 2
                }
                0xbd => {
                    let len = pop!().i()?;
                    stack.push(self.alloc(Obj::Arr(vec![V::N; len.max(0) as usize])));
                    pc += 3
                }
                0xbe => {
                    let array = pop!();
                    let len = match self.obj(array) {
                        Ok(Obj::Arr(items)) => items.len() as i32,
                        _ => tryj!(Err::<i32, Thrown>(
                            self.throw("java/lang/NullPointerException", "arraylength")
                        )),
                    };
                    stack.push(V::I(len));
                    pc += 1
                }
                0xbf => {
                    let exc = pop!();
                    tryj!(Err::<(), Thrown>(Thrown::Java(exc)));
                }
                0xc0 => pc += 3,
                0xc1 => {
                    let name = class.class_name(u16at!(pc + 1)).map_err(fatal)?;
                    let obj = pop!();
                    let yes = self.instance_of(obj, &name)?;
                    stack.push(V::I(i32::from(yes)));
                    pc += 3
                }
                0xc2 | 0xc3 => {
                    pop!();
                    pc += 1
                }
                0xc4 => {
                    let inner = c[pc + 1];
                    let index = usize::from(u16at!(pc + 2));
                    match inner {
                        0x15..=0x19 => {
                            stack.push(locals[index]);
                            pc += 4
                        }
                        0x36..=0x3a => {
                            locals[index] = pop!();
                            pc += 4
                        }
                        0x84 => {
                            let by = i32::from(i16::from_be_bytes([c[pc + 4], c[pc + 5]]));
                            locals[index] = V::I(locals[index].i()?.wrapping_add(by));
                            pc += 6
                        }
                        other => return Err(fatal(format!("wide {other:#x}"))),
                    }
                }
                0xc5 => {
                    let dims = usize::from(c[pc + 3]);
                    let mut sizes = stack.split_off(stack.len() - dims);
                    let sizes: Vec<i32> = sizes.drain(..).map(V::i).collect::<Res<_>>()?;
                    let desc = class.class_name(u16at!(pc + 1)).map_err(fatal)?;
                    let array = self.multi_array(&desc[1..], &sizes);
                    stack.push(array);
                    pc += 4
                }
                0xc6 | 0xc7 => {
                    let v = pop!();
                    if (v == V::N) == (op == 0xc6) {
                        jump!(i16at!(pc + 1));
                    }
                    pc += 3
                }
                0xc8 => jump!(i32at!(pc + 1)),
                other => return Err(fatal(format!("opcode {other:#x}"))),
            }
        }
    }

    fn handler(
        &mut self,
        class: &Rc<Class>,
        code: &crate::class::Code,
        pc: usize,
        exc: V,
    ) -> Res<Option<usize>> {
        let exc_class = match self.obj(exc)? {
            Obj::Inst { class, .. } => class.clone(),
            _ => Rc::from("java/lang/Throwable"),
        };
        for h in &code.handlers {
            if pc < h.start || pc >= h.end {
                continue;
            }
            if h.catch == 0 {
                return Ok(Some(h.handler));
            }
            let catch = class.class_name(h.catch).map_err(fatal)?;
            if self.is_a(&exc_class, &catch)? {
                return Ok(Some(h.handler));
            }
        }
        Ok(None)
    }

    pub fn instance_of(&mut self, obj: V, target: &str) -> Res<bool> {
        if obj == V::N {
            return Ok(false);
        }
        let class = match self.obj(obj)? {
            Obj::Inst { class, .. } => class.clone(),
            Obj::Str(_) => {
                return Ok(matches!(
                    target,
                    "java/lang/String"
                        | "java/lang/Object"
                        | "java/lang/CharSequence"
                        | "java/lang/Comparable"
                ));
            }
            Obj::Nat(nat) => return Ok(natives::nat_instance_of(nat, target)),
            Obj::Arr(_) => return Ok(target.starts_with('[') || target == "java/lang/Object"),
            Obj::Blank(name) => name.clone(),
        };
        self.is_a(&class, target)
    }

    /// `invokespecial` from native code: a constructor or a super call.
    pub fn invoke_special_pub(
        &mut self,
        owner: &str,
        name: &str,
        desc: &str,
        args: Vec<V>,
    ) -> Res<V> {
        self.invoke_special(owner, name, desc, args)
    }

    fn invoke_special(&mut self, owner: &str, name: &str, desc: &str, args: Vec<V>) -> Res<V> {
        // A constructor of a library class: the blank object becomes the native one.
        if let Obj::Blank(class) = self.obj(args[0])? {
            let class = class.clone();
            let made = natives::construct(self, &class, desc, &args[1..])?;
            *self.obj_mut(args[0])? = made;
            return Ok(V::N);
        }
        match self.find_static(owner, name, desc)? {
            Some((class, i)) if class.methods[i].code.is_some() => {
                let method = &class.methods[i] as *const Method;
                // SAFETY: as in invoke_static.
                self.call(&class, unsafe { &*method }, args)
            }
            // `Interface.super.m()`: a default method the owner inherits from one of its own interfaces.
            _ => match self.find_virtual(owner, name, desc)? {
                Some((class, i)) if class.methods[i].code.is_some() => {
                    let method = &class.methods[i] as *const Method;
                    // SAFETY: as in invoke_static.
                    self.call(&class, unsafe { &*method }, args)
                }
                _ => natives::call_special(self, owner, name, desc, &args),
            },
        }
    }

    pub fn array_get(&mut self, array: V, index: i32) -> Res<V> {
        match self.obj(array) {
            Ok(Obj::Arr(items)) => match items.get(index as usize) {
                Some(&v) if index >= 0 => Ok(v),
                _ => Err(self.throw(
                    "java/lang/ArrayIndexOutOfBoundsException",
                    &index.to_string(),
                )),
            },
            _ => Err(self.throw("java/lang/NullPointerException", "array")),
        }
    }

    fn array_set(&mut self, array: V, index: i32, value: V) -> Res<()> {
        let len = match self.obj(array) {
            Ok(Obj::Arr(items)) => items.len(),
            _ => return Err(self.throw("java/lang/NullPointerException", "array")),
        };
        if index < 0 || index as usize >= len {
            return Err(self.throw(
                "java/lang/ArrayIndexOutOfBoundsException",
                &index.to_string(),
            ));
        }
        if let Obj::Arr(items) = self.obj_mut(array)? {
            items[index as usize] = value;
        }
        Ok(())
    }

    fn multi_array(&mut self, element: &str, sizes: &[i32]) -> V {
        let len = sizes[0].max(0) as usize;
        if sizes.len() == 1 {
            let zero = default_of(element);
            return self.alloc(Obj::Arr(vec![zero; len]));
        }
        let items: Vec<V> = (0..len)
            .map(|_| self.multi_array(&element[1..], &sizes[1..]))
            .collect();
        self.alloc(Obj::Arr(items))
    }

    fn arith(&mut self, op: u8, l: V, r: V) -> Res<V> {
        let kind = (op - 0x60) % 4;
        let group = (op - 0x60) / 4;
        Ok(match group {
            // add sub mul div rem
            0..=4 => match (kind, l, r) {
                (0, V::I(a), V::I(b)) => V::I(match group {
                    0 => a.wrapping_add(b),
                    1 => a.wrapping_sub(b),
                    2 => a.wrapping_mul(b),
                    _ if b == 0 => {
                        return Err(self.throw("java/lang/ArithmeticException", "/ by zero"));
                    }
                    3 => a.wrapping_div(b),
                    _ => a.wrapping_rem(b),
                }),
                (1, V::J(a), V::J(b)) => V::J(match group {
                    0 => a.wrapping_add(b),
                    1 => a.wrapping_sub(b),
                    2 => a.wrapping_mul(b),
                    _ if b == 0 => {
                        return Err(self.throw("java/lang/ArithmeticException", "/ by zero"));
                    }
                    3 => a.wrapping_div(b),
                    _ => a.wrapping_rem(b),
                }),
                (2, V::F(a), V::F(b)) => V::F(match group {
                    0 => a + b,
                    1 => a - b,
                    2 => a * b,
                    3 => a / b,
                    _ => a % b,
                }),
                (3, V::D(a), V::D(b)) => V::D(match group {
                    0 => a + b,
                    1 => a - b,
                    2 => a * b,
                    3 => a / b,
                    _ => a % b,
                }),
                _ => return Err(fatal(format!("arithmetic {op:#x} on {l:?} {r:?}"))),
            },
            // neg
            5 => match r {
                V::I(a) => V::I(a.wrapping_neg()),
                V::J(a) => V::J(a.wrapping_neg()),
                V::F(a) => V::F(-a),
                V::D(a) => V::D(-a),
                _ => return Err(fatal("neg")),
            },
            // shl shr ushr (int, long), and or xor
            _ => match (op, l, r) {
                (0x78, V::I(a), V::I(b)) => V::I(a.wrapping_shl(b as u32 & 31)),
                (0x79, V::J(a), V::I(b)) => V::J(a.wrapping_shl(b as u32 & 63)),
                (0x7a, V::I(a), V::I(b)) => V::I(a.wrapping_shr(b as u32 & 31)),
                (0x7b, V::J(a), V::I(b)) => V::J(a.wrapping_shr(b as u32 & 63)),
                (0x7c, V::I(a), V::I(b)) => V::I(((a as u32) >> (b as u32 & 31)) as i32),
                (0x7d, V::J(a), V::I(b)) => V::J(((a as u64) >> (b as u32 & 63)) as i64),
                (0x7e, V::I(a), V::I(b)) => V::I(a & b),
                (0x7f, V::J(a), V::J(b)) => V::J(a & b),
                (0x80, V::I(a), V::I(b)) => V::I(a | b),
                (0x81, V::J(a), V::J(b)) => V::J(a | b),
                (0x82, V::I(a), V::I(b)) => V::I(a ^ b),
                (0x83, V::J(a), V::J(b)) => V::J(a ^ b),
                _ => return Err(fatal(format!("bit operation {op:#x}"))),
            },
        })
    }
}

fn fcmp(a: f64, b: f64, g: bool) -> i32 {
    if a.is_nan() || b.is_nan() {
        if g { 1 } else { -1 }
    } else if a < b {
        -1
    } else if a > b {
        1
    } else {
        0
    }
}

/// Java's float/double to int/long: NaN to 0, out of range saturates.
fn convert(op: u8, v: V) -> Res<V> {
    Ok(match (op, v) {
        (0x85, V::I(a)) => V::J(i64::from(a)),
        (0x86, V::I(a)) => V::F(a as f32),
        (0x87, V::I(a)) => V::D(f64::from(a)),
        (0x88, V::J(a)) => V::I(a as i32),
        (0x89, V::J(a)) => V::F(a as f32),
        (0x8a, V::J(a)) => V::D(a as f64),
        (0x8b, V::F(a)) => V::I(a as i32),
        (0x8c, V::F(a)) => V::J(a as i64),
        (0x8d, V::F(a)) => V::D(f64::from(a)),
        (0x8e, V::D(a)) => V::I(a as i32),
        (0x8f, V::D(a)) => V::J(a as i64),
        (0x90, V::D(a)) => V::F(a as f32),
        (0x91, V::I(a)) => V::I(i32::from(a as i8)),
        (0x92, V::I(a)) => V::I(i32::from(a as u16)),
        (0x93, V::I(a)) => V::I(i32::from(a as i16)),
        _ => return Err(fatal(format!("conversion {op:#x} of {v:?}"))),
    })
}
