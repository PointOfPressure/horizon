//! The Java library the model code uses, done natively: java.lang (String, StringBuilder, Math, boxes, Enum,
//! records), java.util (lists, maps, sets, iterators, streams), Guava's and fastutil's collections, JOML's
//! vectors, and a few game classes that would otherwise pull in the whole game: Identifier, Direction and the
//! helpers of Util. Behaviour follows the Java library where the model code can observe it, notably the
//! iteration order of java.util.HashMap, which decides the order of a model part's children.
use crate::class::{Class, Cp, arg_kinds, return_kind};
use crate::vm::{Obj, Res, Thrown, V, Vm, fatal};
use std::rc::Rc;

/// Game classes the interpreter never loads from the jar: done here instead.
pub fn is_native_class(name: &str) -> bool {
    matches!(
        name,
        "net/minecraft/resources/Identifier"
            | "net/minecraft/core/Direction"
            | "net/minecraft/core/Direction$Axis"
    ) || is_inert_library(name)
        // fastutil's collections done natively; the rest of fastutil runs from its jar.
        || (name.starts_with("it/unimi/dsi/fastutil/")
            && matches!(
                name.rsplit('/').next().unwrap_or(name),
                "ObjectArrayList"
                    | "Object2ObjectArrayMap"
                    | "Object2ObjectLinkedOpenHashMap"
                    | "Reference2IntOpenHashMap"
                    | "Object2IntOpenHashMap"
                    | "Reference2ObjectOpenHashMap"
                    | "Object2ObjectOpenHashMap"
                    | "Int2ObjectOpenHashMap"
            ))
}

/// The six directions, in their declaration order: (name, step x, y, z).
pub const DIRECTIONS: [(&str, i32, i32, i32); 6] = [
    ("DOWN", 0, -1, 0),
    ("UP", 0, 1, 0),
    ("NORTH", 0, 0, -1),
    ("SOUTH", 0, 0, 1),
    ("WEST", -1, 0, 0),
    ("EAST", 1, 0, 0),
];
const DIRECTION: &str = "net/minecraft/core/Direction";
/// Each direction's horizontal data value, by ordinal.
const HORIZONTAL: [i32; 6] = [-1, -1, 2, 0, 1, 3];
const AXES: [&str; 3] = ["X", "Y", "Z"];
const AXIS: &str = "net/minecraft/core/Direction$Axis";

#[derive(Clone)]
pub struct Lambda {
    /// The implementation's method handle kind (5 virtual, 6 static, 7 special, 8 new, 9 interface).
    pub kind: u8,
    pub class: Rc<str>,
    pub name: Rc<str>,
    pub desc: Rc<str>,
    pub captured: Vec<V>,
    /// The functional interface method's erased descriptor, to box a primitive result.
    pub erased: Rc<str>,
}

#[derive(Clone)]
pub enum Collector {
    ToList,
    ToSet,
    /// key function, value function, merge function (or null), map supplier (or null)
    ToMap(V, V, V, V),
    Joining(Rc<str>),
}

/// A key as maps compare it.
#[derive(Clone, PartialEq, Debug)]
pub enum Key {
    Str(Rc<str>),
    Int(i64),
    Bits(u64),
    Enum(Rc<str>, i32),
    Ident(Rc<str>, Rc<str>),
    Ref(u32),
    /// A List by its contents, as List.equals compares lists.
    Seq(Vec<Key>),
    Null,
}

/// java.util.HashMap as JDK 25 has it, for its iteration order: buckets by the spread hash, each in insertion
/// order; the table made on the first put (16 slots, or the threshold a constructor or putAll set), doubled once
/// the size passes three quarters of it, every bucket split in order.
#[derive(Clone)]
pub struct JMap {
    /// Empty until the first put (Java's `table == null`).
    table: Vec<Vec<(Key, i32, V, V)>>,
    threshold: usize,
    len: usize,
    /// fastutil's defaultReturnValue: what a primitive-valued get answers for a missing key.
    pub dflt: Option<V>,
}

/// HashMap.tableSizeFor: the power of two at or above `wanted`.
pub fn table_size_for(wanted: usize) -> usize {
    wanted.max(1).next_power_of_two()
}

impl JMap {
    /// `new HashMap<>()`.
    pub fn new() -> Self {
        Self {
            table: Vec::new(),
            threshold: 0,
            len: 0,
            dflt: None,
        }
    }
    /// `new HashMap<>(initialCapacity)`.
    pub fn with_initial(initial: usize) -> Self {
        Self {
            table: Vec::new(),
            threshold: table_size_for(initial),
            len: 0,
            dflt: None,
        }
    }
    fn resize(&mut self) {
        let old_cap = self.table.len();
        let cap = if old_cap > 0 {
            old_cap * 2
        } else if self.threshold > 0 {
            self.threshold
        } else {
            16
        };
        self.threshold = (cap as f32 * 0.75) as usize;
        let old = std::mem::replace(&mut self.table, vec![Vec::new(); cap]);
        for bucket in old {
            for entry in bucket {
                let i = (entry.1 as u32 as usize) & (cap - 1);
                self.table[i].push(entry);
            }
        }
    }
    fn index(&self, hash: i32) -> usize {
        (hash as u32 as usize) & (self.table.len() - 1)
    }
    pub fn get(&self, key: &Key, hash: i32) -> Option<V> {
        if self.table.is_empty() {
            return None;
        }
        self.table[self.index(hash)]
            .iter()
            .find(|(k, ..)| k == key)
            .map(|e| e.3)
    }
    pub fn put(&mut self, key: Key, hash: i32, k: V, v: V) -> Option<V> {
        if self.table.is_empty() {
            self.resize();
        }
        let i = self.index(hash);
        if let Some(entry) = self.table[i].iter_mut().find(|e| e.0 == key) {
            return Some(std::mem::replace(&mut entry.3, v));
        }
        self.table[i].push((key, hash, k, v));
        self.len += 1;
        if self.len > self.threshold {
            self.resize();
        }
        None
    }
    /// HashMap.putMapEntries (putAll, and the copy constructor): sized for the incoming entries first.
    pub fn put_all(&mut self, entries: Vec<(Key, i32, V, V)>) {
        let s = entries.len();
        if s == 0 {
            return;
        }
        if self.table.is_empty() {
            let t = (s as f64 / 0.75).ceil() as usize;
            if t > self.threshold {
                self.threshold = table_size_for(t);
            }
        } else {
            while s > self.threshold {
                self.resize();
            }
        }
        for (key, hash, k, v) in entries {
            self.put(key, hash, k, v);
        }
    }
    pub fn remove(&mut self, key: &Key, hash: i32) -> Option<V> {
        if self.table.is_empty() {
            return None;
        }
        let i = self.index(hash);
        let at = self.table[i].iter().position(|e| &e.0 == key)?;
        self.len -= 1;
        Some(self.table[i].remove(at).3)
    }
    pub fn entries(&self) -> Vec<(V, V)> {
        self.table
            .iter()
            .flat_map(|b| b.iter().map(|e| (e.2, e.3)))
            .collect()
    }
    pub fn len(&self) -> usize {
        self.len
    }
}

#[derive(Clone)]
pub enum Nat {
    List(Vec<V>),
    /// java.util.HashMap order.
    HMap(JMap),
    /// Insertion order: LinkedHashMap, Guava's immutable maps, fastutil's array maps.
    LMap(Vec<(Key, V, V)>),
    /// java.util.EnumMap: in the keys' ordinal order.
    EMap(Vec<(Key, V, V)>),
    HSet(JMap),
    LSet(Vec<(Key, V)>),
    EnumSet {
        class: Rc<str>,
        bits: u64,
    },
    Iter {
        items: Vec<V>,
        at: usize,
    },
    Entry(V, V),
    MapBuilder(Vec<(Key, V, V)>),
    ListBuilder(Vec<V>),
    Lambda(Lambda),
    Vec3([f32; 3]),
    Enum {
        class: Rc<str>,
        ordinal: i32,
    },
    Ident(Rc<str>, Rc<str>),
    Sb(String),
    Stream(Vec<V>),
    Collector(Collector),
    Opt(Option<V>),
    Boxed(V),
    ClassRef(Rc<str>),
    Object,
    /// A builder whose setters answer itself (Guava's MapMaker): only what it finally builds matters.
    Fluent(Rc<str>),
    /// Guava's LoadingCache: every get asks the loader (the tables never depend on what is cached).
    Cache(V),
    /// java.util.BitSet, in 64-bit words.
    Bits(Vec<u64>),
    /// java.util.regex.Pattern (a small subset: literals, `.`, classes, `*` `+` `?`, anchors).
    Regex(Rc<str>),
    /// A Pattern's matcher over one text.
    Matcher(Rc<str>, Rc<str>),
    /// A ThreadLocal: one thread, so one value.
    Local(V),
    /// Suppliers.memoize: the supplier, and its value once asked for (lazily: it breaks start-up cycles).
    Memo(V, Option<V>),
    /// ScopedValue.where(...) carriers: the values to bind while run/call runs.
    Scoped(Vec<(V, V)>),
    /// A value of a library the models never use (serialization codecs, logging): every call on it does nothing
    /// and answers another inert value.
    Inert,
}

/// Libraries whose objects the model code builds in static fields but never uses for a model.
thread_local! {
    // Set while Mojang's library jars are loaded beside the game (the bootstrap): JOML then runs from its jar.
    pub static WITH_LIBRARIES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn is_inert_library(owner: &str) -> bool {
    // The game's own codec classes: serialization only, never part of a model.
    let simple = owner.rsplit('/').next().unwrap_or(owner);
    (owner.starts_with("net/minecraft/") && (simple.contains("Codec") || owner.starts_with("net/minecraft/network/")))
        || owner.starts_with("java/time/")
        // JOML's matrices and quaternions: renderers' transforms, never a model's (models use Vector3f only).
        || (owner.starts_with("org/joml/")
            && !matches!(owner, "org/joml/Vector3f" | "org/joml/Vector3fc")
            && !WITH_LIBRARIES.with(std::cell::Cell::get))
        || owner.starts_with("com/mojang/serialization/")
        || owner.starts_with("com/mojang/datafixers/")
        // Save-file upgrades: the tables never read old saves.
        || owner.starts_with("net/minecraft/util/datafix/")
        || owner.starts_with("com/mojang/logging/")
        || owner.starts_with("org/slf4j/")
        || owner.starts_with("org/apache/")
        || owner.starts_with("io/netty/")
        // Bootstrap's side effects, never part of a table: ids, threads, timing, the environment.
        || matches!(owner, "java/util/UUID" | "java/util/Date" | "java/util/HexFormat" | "java/lang/Thread" | "java/lang/Runtime" | "java/time/Instant" | "java/util/Locale" | "java/lang/ProcessHandle" | "java/lang/management/ManagementFactory")
        || owner.starts_with("java/nio/")
        || owner.starts_with("java/text/")
        || owner.starts_with("java/io/")
        || owner.starts_with("java/net/")
        || owner.starts_with("java/security/")
        || owner.starts_with("java/util/logging/")
        || owner.starts_with("com/google/common/escape/")
        || owner.starts_with("com/google/common/base/Stopwatch")
        || owner.starts_with("com/google/common/base/Ticker")
        || owner.starts_with("com/google/common/util/concurrent/")
        || owner.starts_with("java/util/concurrent/")
        || owner.starts_with("com/mojang/authlib/")
        || owner.starts_with("com/mojang/jtracy/")
}

/// What an inert call returns for its descriptor: nothing, a zero, or another inert value.
fn inert_result(vm: &mut Vm, desc: &str) -> V {
    // An inert text is empty, so it can be joined into other text.
    if desc.ends_with(")Ljava/lang/String;") {
        return vm.string("");
    }
    match return_kind(desc) {
        b'V' => V::N,
        b'J' => V::J(0),
        b'F' => V::F(0.0),
        b'D' => V::D(0.0),
        b'L' => vm.alloc(Obj::Nat(Nat::Inert)),
        _ => V::I(0),
    }
}

/// Java's String.hashCode, over UTF-16 code units.
pub fn java_hash(text: &str) -> i32 {
    text.encode_utf16()
        .fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(c)))
}

fn spread(h: i32) -> i32 {
    h ^ ((h as u32) >> 16) as i32
}

/// A map key and its spread hash (Java's for strings, numbers and identifiers; an order-preserving stand-in
/// for identity hashes, whose order a real JVM does not fix either).
fn key_of(vm: &Vm, v: V) -> Res<(Key, i32)> {
    let (key, hash) = key_raw(vm, v)?;
    Ok((key, spread(hash)))
}

/// A value's map key and its unspread hash.
fn key_raw(vm: &Vm, v: V) -> Res<(Key, i32)> {
    if let V::R(r) = v {
        if let Obj::Nat(Nat::List(items)) = &vm.heap[r as usize] {
            // List.hashCode: 31 * h + each element's hash, from 1.
            let mut keys = Vec::with_capacity(items.len());
            let mut h: i32 = 1;
            for &item in items {
                let (k, eh) = key_raw(vm, item)?;
                h = h.wrapping_mul(31).wrapping_add(eh);
                keys.push(k);
            }
            return Ok((Key::Seq(keys), h));
        }
    }
    let key = match v {
        V::N => return Ok((Key::Null, 0)),
        V::I(i) => Key::Int(i64::from(i)),
        V::J(j) => Key::Int(j),
        V::F(f) => Key::Bits(u64::from(f.to_bits())),
        V::D(d) => Key::Bits(d.to_bits()),
        V::R(r) => match &vm.heap[r as usize] {
            Obj::Str(s) => Key::Str(s.clone()),
            Obj::Nat(Nat::Boxed(V::I(i))) => Key::Int(i64::from(*i)),
            Obj::Nat(Nat::Boxed(V::F(f))) => Key::Bits(u64::from(f.to_bits())),
            Obj::Nat(Nat::Enum { class, ordinal }) => Key::Enum(class.clone(), *ordinal),
            Obj::Nat(Nat::Ident(ns, path)) => Key::Ident(ns.clone(), path.clone()),
            // An enum of the jar: by its ordinal.
            Obj::Inst { class, fields } if fields.contains_key("$ordinal") => {
                match fields["$ordinal"] {
                    V::I(o) => Key::Enum(class.clone(), o),
                    _ => Key::Ref(r),
                }
            }
            _ => Key::Ref(r),
        },
    };
    let hash = match &key {
        Key::Str(s) => java_hash(s),
        Key::Int(i) => *i as i32,
        Key::Bits(b) => *b as i32,
        Key::Ident(ns, path) => java_hash(ns).wrapping_mul(31).wrapping_add(java_hash(path)),
        Key::Enum(_, o) => *o,
        Key::Ref(_) | Key::Null | Key::Seq(_) => 0,
    };
    Ok((key, hash))
}

/// EnumMap's put: kept in ordinal order.
fn emap_put(entries: &mut Vec<(Key, V, V)>, key: Key, k: V, v: V) -> Option<V> {
    if let Some(e) = entries.iter_mut().find(|e| e.0 == key) {
        return Some(std::mem::replace(&mut e.2, v));
    }
    let ordinal = |k: &Key| match k {
        Key::Enum(_, o) => *o,
        _ => i32::MAX,
    };
    let at = entries
        .iter()
        .position(|e| ordinal(&e.0) > ordinal(&key))
        .unwrap_or(entries.len());
    entries.insert(at, (key, k, v));
    None
}

fn lmap_put(entries: &mut Vec<(Key, V, V)>, key: Key, k: V, v: V) -> Option<V> {
    if let Some(e) = entries.iter_mut().find(|e| e.0 == key) {
        return Some(std::mem::replace(&mut e.2, v));
    }
    entries.push((key, k, v));
    None
}

pub fn get_field(nat: &Nat, name: &str) -> Res<V> {
    match (nat, name) {
        (Nat::Vec3(v), "x") => Ok(V::F(v[0])),
        (Nat::Vec3(v), "y") => Ok(V::F(v[1])),
        (Nat::Vec3(v), "z") => Ok(V::F(v[2])),
        _ => Err(fatal(format!("no field {name} on a library object"))),
    }
}

pub fn set_field(nat: &mut Nat, name: &str, value: V) -> Res<()> {
    match (nat, name) {
        (Nat::Vec3(v), "x") => v[0] = value.f()?,
        (Nat::Vec3(v), "y") => v[1] = value.f()?,
        (Nat::Vec3(v), "z") => v[2] = value.f()?,
        _ => return Err(fatal(format!("cannot set {name} on a library object"))),
    }
    Ok(())
}

pub fn nat_instance_of(nat: &Nat, target: &str) -> bool {
    let simple = target.rsplit('/').next().unwrap_or(target);
    match nat {
        Nat::List(_) | Nat::ListBuilder(_) => matches!(
            simple,
            "List" | "Collection" | "Iterable" | "ArrayList" | "ImmutableList" | "Object"
        ),
        Nat::HMap(_) | Nat::LMap(_) | Nat::EMap(_) => matches!(
            simple,
            "Map"
                | "HashMap"
                | "LinkedHashMap"
                | "ImmutableMap"
                | "Object2ObjectArrayMap"
                | "EnumMap"
                | "Object"
        ),
        Nat::HSet(_) | Nat::LSet(_) | Nat::EnumSet { .. } => matches!(
            simple,
            "Set" | "Collection" | "Iterable" | "HashSet" | "EnumSet" | "Object"
        ),
        Nat::Lambda(_) => true,
        Nat::Vec3(_) => matches!(simple, "Vector3f" | "Vector3fc" | "Object"),
        Nat::Enum { class, .. } => {
            &**class == target || matches!(target, "java/lang/Enum" | "java/lang/Object")
        }
        Nat::Ident(..) => matches!(simple, "Identifier" | "Object"),
        Nat::Boxed(V::I(_)) => matches!(simple, "Integer" | "Number" | "Object"),
        Nat::Boxed(V::F(_)) => matches!(simple, "Float" | "Number" | "Object"),
        Nat::Boxed(V::D(_)) => matches!(simple, "Double" | "Number" | "Object"),
        _ => target == "java/lang/Object",
    }
}

fn nat(vm: &Vm, v: V) -> Res<Option<Nat>> {
    Ok(match vm.obj(v)? {
        Obj::Nat(n) => Some(n.clone()),
        _ => None,
    })
}

fn boxed(vm: &mut Vm, v: V) -> V {
    // Integer.valueOf's cache: -128 to 127 are one object each, so `==` on them holds as in Java. (Booleans box
    // the same way here, as 0 and 1, and so are one object each too, like Boolean.TRUE and FALSE.)
    if let V::I(i) = v {
        if (-128..=127).contains(&i) {
            if let Some(&cached) = vm.enums.get(&(Rc::from("$box"), i)) {
                return cached;
            }
            let made = vm.alloc(Obj::Nat(Nat::Boxed(v)));
            vm.enums.insert((Rc::from("$box"), i), made);
            return made;
        }
    }
    vm.alloc(Obj::Nat(Nat::Boxed(v)))
}

fn unbox(vm: &Vm, v: V) -> Res<V> {
    match v {
        V::R(_) => match vm.obj(v)? {
            Obj::Nat(Nat::Boxed(inner)) => Ok(*inner),
            _ => Ok(v),
        },
        other => Ok(other),
    }
}

/// A native enum constant: the same object every time, as Java's constants are.
pub fn enum_const(vm: &mut Vm, class: &str, ordinal: i32) -> V {
    let key = (Rc::<str>::from(class), ordinal);
    if let Some(&v) = vm.enums.get(&key) {
        return v;
    }
    let v = vm.alloc(Obj::Nat(Nat::Enum {
        class: key.0.clone(),
        ordinal,
    }));
    vm.enums.insert(key, v);
    v
}

fn direction(vm: &mut Vm, ordinal: i32) -> V {
    enum_const(vm, DIRECTION, ordinal)
}

/// The elements of a collection (or iterable, or array) in iteration order.
pub fn elements(vm: &mut Vm, v: V) -> Res<Vec<V>> {
    if let Obj::Arr(items) = vm.obj(v)? {
        return Ok(items.clone());
    }
    Ok(match nat(vm, v)? {
        Some(Nat::List(items) | Nat::ListBuilder(items) | Nat::Stream(items)) => items,
        Some(Nat::HSet(map)) => map.entries().into_iter().map(|(k, _)| k).collect(),
        Some(Nat::LSet(items)) => items.into_iter().map(|(_, v)| v).collect(),
        Some(Nat::EnumSet { class, bits }) => {
            let mut out = Vec::new();
            for o in 0..64 {
                if bits & (1 << o) != 0 {
                    out.push(enum_const(vm, &class, o));
                }
            }
            out
        }
        Some(Nat::Iter { items, at }) => items[at..].to_vec(),
        Some(Nat::Opt(o)) => o.into_iter().collect(),
        Some(Nat::Inert) => Vec::new(),
        // A collection whose code runs from a jar (fastutil's): walk its own iterator.
        None if matches!(vm.obj(v)?, Obj::Inst { .. }) => {
            let iter = vm.invoke_virtual(
                "java/lang/Iterable",
                "iterator",
                "()Ljava/util/Iterator;",
                vec![v],
            )?;
            let mut out = Vec::new();
            while vm
                .invoke_virtual("java/util/Iterator", "hasNext", "()Z", vec![iter])?
                .i()?
                != 0
            {
                out.push(vm.invoke_virtual(
                    "java/util/Iterator",
                    "next",
                    "()Ljava/lang/Object;",
                    vec![iter],
                )?);
            }
            out
        }
        _ => return Err(fatal("not a collection")),
    })
}

/// A map's entries in iteration order.
pub fn map_entries_pub(vm: &Vm, v: V) -> Res<Vec<(V, V)>> {
    map_entries(vm, v)
}

fn map_entries(vm: &Vm, v: V) -> Res<Vec<(V, V)>> {
    Ok(match nat(vm, v)? {
        Some(Nat::HMap(map)) => map.entries(),
        Some(Nat::LMap(entries) | Nat::EMap(entries) | Nat::MapBuilder(entries)) => {
            entries.into_iter().map(|e| (e.1, e.2)).collect()
        }
        _ => return Err(fatal("not a map")),
    })
}

fn new_list(vm: &mut Vm, items: Vec<V>) -> V {
    vm.alloc(Obj::Nat(Nat::List(items)))
}

fn new_lset(vm: &mut Vm, items: Vec<V>) -> Res<V> {
    let mut set: Vec<(Key, V)> = Vec::new();
    for v in items {
        let (key, _) = key_of(vm, v)?;
        if !set.iter().any(|e| e.0 == key) {
            set.push((key, v));
        }
    }
    Ok(vm.alloc(Obj::Nat(Nat::LSet(set))))
}

/// How a HashSet starts: `new HashSet<>()`, `new HashSet<>(collection)`, or with an initial capacity.
#[derive(Clone, Copy)]
enum SetSize {
    Default,
    Copy,
    Initial(usize),
}

fn new_hset(vm: &mut Vm, items: Vec<V>, size: SetSize) -> Res<V> {
    let mut map = match size {
        SetSize::Default => JMap::new(),
        // HashSet(Collection): Math.max((int) (c.size() / .75f) + 1, 16).
        SetSize::Copy => {
            JMap::with_initial((((items.len() as f32) / 0.75f32) as usize + 1).max(16))
        }
        SetSize::Initial(n) => JMap::with_initial(n),
    };
    for v in items {
        let (key, hash) = key_of(vm, v)?;
        map.put(key, hash, v, V::N);
    }
    Ok(vm.alloc(Obj::Nat(Nat::HSet(map))))
}

fn new_lmap(vm: &mut Vm, pairs: Vec<(V, V)>) -> Res<V> {
    let mut entries = Vec::new();
    for (k, v) in pairs {
        let (key, _) = key_of(vm, k)?;
        lmap_put(&mut entries, key, k, v);
    }
    Ok(vm.alloc(Obj::Nat(Nat::LMap(entries))))
}

/// `new HashMap<>(map)` (the entries of `pairs` put through putMapEntries), or an empty `new HashMap<>()`.
fn new_hmap(vm: &mut Vm, pairs: Vec<(V, V)>) -> Res<V> {
    let mut map = JMap::new();
    map.put_all(keyed(vm, pairs)?);
    Ok(vm.alloc(Obj::Nat(Nat::HMap(map))))
}

fn keyed(vm: &Vm, pairs: Vec<(V, V)>) -> Res<Vec<(Key, i32, V, V)>> {
    pairs
        .into_iter()
        .map(|(k, v)| key_of(vm, k).map(|(key, hash)| (key, hash, k, v)))
        .collect()
}

fn enum_set(vm: &Vm, items: &[V]) -> Res<(Rc<str>, u64)> {
    let mut class: Rc<str> = DIRECTION.into();
    let mut bits = 0u64;
    for &v in items {
        match nat(vm, v)? {
            Some(Nat::Enum { class: c, ordinal }) => {
                class = c;
                bits |= 1 << ordinal;
            }
            _ => return Err(fatal("an EnumSet of something other than a native enum")),
        }
    }
    Ok((class, bits))
}

/// The constants of the enum a Class value names, in ordinal order.
fn enum_values(vm: &mut Vm, class: V) -> Res<Vec<V>> {
    let name = match nat(vm, class)? {
        Some(Nat::ClassRef(c)) => c,
        _ => return Err(fatal("expected a Class")),
    };
    if &*name == DIRECTION {
        return Ok((0..6).map(|o| direction(vm, o)).collect());
    }
    if &*name == AXIS {
        return Ok((0..3).map(|o| enum_const(vm, AXIS, o)).collect());
    }
    let values = vm.invoke_static(&name, "values", &format!("()[L{name};"), Vec::new())?;
    elements(vm, values)
}

/// Java's text for a value of descriptor kind `kind` (String.valueOf).
pub fn to_text(vm: &mut Vm, v: V, kind: u8) -> Res<String> {
    Ok(match (kind, v) {
        (b'Z', V::I(i)) => (i != 0).to_string(),
        (b'C', V::I(i)) => char::from_u32(i as u32).unwrap_or('?').to_string(),
        (_, V::I(i)) => i.to_string(),
        (_, V::J(j)) => j.to_string(),
        (_, V::F(f)) => crate::out::java_float(f),
        (_, V::D(d)) => crate::out::java_double(d),
        (_, V::N) => "null".into(),
        (_, V::R(_)) => {
            let text = vm.invoke_virtual(
                "java/lang/Object",
                "toString",
                "()Ljava/lang/String;",
                vec![v],
            )?;
            vm.str_of(text)?.to_string()
        }
    })
}

fn java_max_f(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() && b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else {
        a.max(b)
    }
}

fn java_min_f(a: f32, b: f32) -> f32 {
    if a.is_nan() || b.is_nan() {
        f32::NAN
    } else if a == 0.0 && b == 0.0 {
        if a.is_sign_negative() || b.is_sign_negative() {
            -0.0
        } else {
            0.0
        }
    } else {
        a.min(b)
    }
}

// ---- statics ----------------------------------------------------------------------------------------------

pub fn get_static(vm: &mut Vm, owner: &str, name: &str) -> Res<V> {
    if is_inert_library(owner) {
        return Ok(vm.alloc(Obj::Nat(Nat::Inert)));
    }
    // A native class's codecs: serialization only.
    if name.contains("CODEC") {
        return Ok(vm.alloc(Obj::Nat(Nat::Inert)));
    }
    // The primitive classes (Float.TYPE ...), for reflection that is then refused.
    if name == "TYPE" && owner.starts_with("java/lang/") {
        let prim = owner.rsplit('/').next().unwrap_or(owner).to_lowercase();
        return Ok(vm.alloc(Obj::Nat(Nat::ClassRef(Rc::from(prim)))));
    }
    // Console output: written nowhere.
    if owner == "java/lang/System" && matches!(name, "out" | "err") {
        return Ok(vm.alloc(Obj::Nat(Nat::Inert)));
    }
    if owner == DIRECTION {
        if matches!(name, "VALUES" | "BY_3D_DATA") {
            let items: Vec<V> = (0..6).map(|o| direction(vm, o)).collect();
            return Ok(vm.alloc(Obj::Arr(items)));
        }
        if name == "BY_2D_DATA" {
            let items: Vec<V> = [3, 4, 2, 5].iter().map(|&o| direction(vm, o)).collect();
            return Ok(vm.alloc(Obj::Arr(items)));
        }
        if let Some(o) = DIRECTIONS.iter().position(|d| d.0 == name) {
            return Ok(direction(vm, o as i32));
        }
    }
    if owner == AXIS {
        if name == "VALUES" {
            let items: Vec<V> = (0..3).map(|o| enum_const(vm, AXIS, o)).collect();
            return Ok(vm.alloc(Obj::Arr(items)));
        }
        if let Some(o) = AXES.iter().position(|a| *a == name) {
            return Ok(enum_const(vm, AXIS, o as i32));
        }
    }
    Err(fatal(format!("native static field {owner}.{name}")))
}

/// A static call done natively, or None to interpret it from the jar.
pub fn call_static(vm: &mut Vm, owner: &str, name: &str, desc: &str, args: &[V]) -> Res<Option<V>> {
    if is_inert_library(owner) {
        return Ok(Some(inert_result(vm, desc)));
    }
    let a = |i: usize| args[i];
    let v = match (owner, name) {
        // Codec factories of StringRepresentable enums: serialization only.
        (
            "net/minecraft/util/StringRepresentable",
            "fromEnum" | "fromEnumWithMapping" | "fromValues" | "keys" | "createNameLookup",
        ) => inert_result(vm, desc),
        ("net/minecraft/util/Util", "makeEnumMap") => {
            let mut entries = Vec::new();
            for constant in enum_values(vm, a(0))? {
                let value = vm.call_function(a(1), "apply", &[constant])?;
                let (key, _) = key_of(vm, constant)?;
                emap_put(&mut entries, key, constant, value);
            }
            vm.alloc(Obj::Nat(Nat::EMap(entries)))
        }
        ("net/minecraft/util/Util", "make") if args.len() == 1 => {
            vm.call_function(a(0), "get", &[])?
        }
        ("net/minecraft/util/Util", "make") => {
            vm.call_function(a(1), "accept", &[a(0)])?;
            a(0)
        }
        ("net/minecraft/util/Util", "allOfEnumExcept") => {
            let except = if desc.contains("[L") {
                elements(vm, a(0))?
            } else {
                vec![a(0)]
            };
            let (class, bits) = enum_set(vm, &except)?;
            vm.alloc(Obj::Nat(Nat::EnumSet {
                class,
                bits: 0b11_1111 & !bits,
            }))
        }
        ("net/minecraft/resources/Identifier", "withDefaultNamespace") => {
            let path = vm.str_of(a(0))?;
            vm.alloc(Obj::Nat(Nat::Ident("minecraft".into(), path)))
        }
        ("net/minecraft/resources/Identifier", "fromNamespaceAndPath") => {
            let ns = vm.str_of(a(0))?;
            let path = vm.str_of(a(1))?;
            vm.alloc(Obj::Nat(Nat::Ident(ns, path)))
        }
        ("net/minecraft/resources/Identifier", "parse" | "tryParse") => {
            let text = vm.str_of(a(0))?;
            let (ns, path) = text.split_once(':').unwrap_or(("minecraft", &text));
            vm.alloc(Obj::Nat(Nat::Ident(ns.into(), path.into())))
        }
        ("net/minecraft/core/Direction$Axis", "values") => {
            let items: Vec<V> = (0..3).map(|o| enum_const(vm, AXIS, o)).collect();
            vm.alloc(Obj::Arr(items))
        }
        // Direction.getNearest(x, y, z, orElse), exactly as the jar has it: the axis strictly largest in size.
        ("net/minecraft/core/Direction", "getNearest")
            if desc.starts_with("(III") || desc.starts_with("(Lnet/minecraft/core/Vec3i;") =>
        {
            let (x, y, z, or_else) = if desc.starts_with("(III") {
                (a(0).i()?, a(1).i()?, a(2).i()?, a(3))
            } else {
                (
                    vm.field(a(0), "x")?.i()?,
                    vm.field(a(0), "y")?.i()?,
                    vm.field(a(0), "z")?.i()?,
                    a(1),
                )
            };
            let (ax, ay, az) = (x.wrapping_abs(), y.wrapping_abs(), z.wrapping_abs());
            if ax > az && ax > ay {
                direction(vm, if x < 0 { 4 } else { 5 })
            } else if az > ax && az > ay {
                direction(vm, if z < 0 { 2 } else { 3 })
            } else if ay > ax && ay > az {
                direction(vm, if y < 0 { 0 } else { 1 })
            } else {
                or_else
            }
        }
        ("net/minecraft/core/Direction", "values") => {
            let items: Vec<V> = (0..6).map(|o| direction(vm, o)).collect();
            vm.alloc(Obj::Arr(items))
        }
        ("net/minecraft/core/Direction", "from3DDataValue" | "byOrdinal") => {
            let o = a(0).i()?.rem_euclid(6);
            direction(vm, o)
        }
        ("java/lang/Math", _) | ("java/lang/StrictMath", _) => {
            return math(name, desc, args).map(Some);
        }
        ("java/lang/Float", "valueOf") if desc.starts_with("(F") => boxed(vm, a(0)),
        ("java/lang/Integer", "valueOf") if desc.starts_with("(I") => boxed(vm, a(0)),
        ("java/lang/Double", "valueOf") if desc.starts_with("(D") => boxed(vm, a(0)),
        ("java/lang/Boolean", "valueOf") if desc.starts_with("(Z") => boxed(vm, a(0)),
        ("java/lang/Float", "floatToIntBits") => {
            let f = a(0).f()?;
            V::I(if f.is_nan() {
                0x7fc0_0000
            } else {
                f.to_bits() as i32
            })
        }
        ("java/lang/Float", "floatToRawIntBits") => V::I(a(0).f()?.to_bits() as i32),
        ("java/lang/Double", "longBitsToDouble") => V::D(f64::from_bits(a(0).j()? as u64)),
        ("java/lang/Double", "doubleToRawLongBits") => V::J(a(0).d()?.to_bits() as i64),
        ("java/lang/Double", "doubleToLongBits") => {
            let d = a(0).d()?;
            V::J(if d.is_nan() {
                0x7ff8_0000_0000_0000
            } else {
                d.to_bits() as i64
            })
        }
        ("java/lang/Double", "isNaN") => V::I(i32::from(a(0).d()?.is_nan())),
        ("java/lang/Double", "compare") => V::I(a(0).d()?.total_cmp(&a(1).d()?) as i32),
        ("java/lang/Float", "isFinite") => V::I(i32::from(a(0).f()?.is_finite())),
        ("java/lang/Float", "max") => V::F(java_max_f(a(0).f()?, a(1).f()?)),
        ("java/lang/Float", "min") => V::F(java_min_f(a(0).f()?, a(1).f()?)),
        ("java/lang/Long", "valueOf") if desc.starts_with("(J") => boxed(vm, a(0)),
        ("java/lang/Long", "hashCode") => {
            let j = a(0).j()?;
            V::I((j ^ (j >> 32)) as i32)
        }
        ("java/lang/Integer", "parseInt") => {
            let text = vm.str_of(a(0))?;
            match text.parse::<i32>() {
                Ok(i) => V::I(i),
                Err(_) => return Err(vm.throw("java/lang/NumberFormatException", &text)),
            }
        }
        ("java/lang/Integer", "compare") => V::I(a(0).i()?.cmp(&a(1).i()?) as i32),
        ("java/lang/Character", "valueOf") => boxed(vm, a(0)),
        ("java/lang/Boolean", "hashCode") => V::I(if a(0).i()? != 0 { 1231 } else { 1237 }),
        ("java/lang/Float", "intBitsToFloat") => V::F(f32::from_bits(a(0).i()? as u32)),
        ("java/lang/Float", "isNaN") => V::I(i32::from(a(0).f()?.is_nan())),
        ("java/lang/Float", "compare") => {
            let (x, y) = (a(0).f()?, a(1).f()?);
            V::I(x.total_cmp(&y) as i32)
        }
        ("java/lang/Float", "hashCode") => {
            let f = a(0).f()?;
            V::I(if f.is_nan() {
                0x7fc0_0000
            } else {
                f.to_bits() as i32
            })
        }
        ("java/lang/Integer", "toString") => {
            let text = a(0).i()?.to_string();
            vm.string(&text)
        }
        ("java/lang/Integer", "hashCode") => a(0),
        ("java/lang/Integer", "max") => V::I(a(0).i()?.max(a(1).i()?)),
        ("java/lang/Integer", "min") => V::I(a(0).i()?.min(a(1).i()?)),
        ("java/lang/String", "valueOf") => {
            let kind = arg_kinds(desc)[0];
            let text = to_text(vm, a(0), kind)?;
            vm.string(&text)
        }
        ("java/lang/String", "format") => {
            let format = vm.str_of(a(0))?;
            let values = elements(vm, a(1))?;
            let text = java_format(vm, &format, &values)?;
            vm.string(&text)
        }
        // Bit and number helpers of java.lang, as the JDK computes them.
        ("java/lang/Long", "numberOfLeadingZeros") => V::I(a(0).j()?.leading_zeros() as i32),
        ("java/lang/Long", "numberOfTrailingZeros") => V::I(a(0).j()?.trailing_zeros() as i32),
        ("java/lang/Long", "bitCount") => V::I(a(0).j()?.count_ones() as i32),
        ("java/lang/Long", "highestOneBit") => {
            let x = a(0).j()?;
            V::J(if x == 0 {
                0
            } else {
                (1u64 << (63 - x.leading_zeros())) as i64
            })
        }
        ("java/lang/Long", "rotateLeft") => V::J(a(0).j()?.rotate_left(a(1).i()? as u32 & 63)),
        ("java/lang/Long", "rotateRight") => V::J(a(0).j()?.rotate_right(a(1).i()? as u32 & 63)),
        ("java/lang/Long", "compare") => V::I(a(0).j()?.cmp(&a(1).j()?) as i32),
        ("java/lang/Long", "signum") => V::I(a(0).j()?.signum() as i32),
        ("java/lang/Integer", "numberOfLeadingZeros") => V::I(a(0).i()?.leading_zeros() as i32),
        ("java/lang/Integer", "numberOfTrailingZeros") => V::I(a(0).i()?.trailing_zeros() as i32),
        ("java/lang/Integer", "bitCount") => V::I(a(0).i()?.count_ones() as i32),
        ("java/lang/Integer", "highestOneBit") => {
            let x = a(0).i()?;
            V::I(if x == 0 {
                0
            } else {
                (1u32 << (31 - x.leading_zeros())) as i32
            })
        }
        ("java/lang/Integer", "lowestOneBit") => {
            let x = a(0).i()?;
            V::I(x & x.wrapping_neg())
        }
        ("java/lang/Integer", "rotateLeft") => V::I(a(0).i()?.rotate_left(a(1).i()? as u32 & 31)),
        ("java/lang/Integer", "rotateRight") => V::I(a(0).i()?.rotate_right(a(1).i()? as u32 & 31)),
        ("java/lang/Integer", "compare") => V::I(a(0).i()?.cmp(&a(1).i()?) as i32),
        ("java/lang/Integer", "signum") => V::I(a(0).i()?.signum()),
        ("java/lang/Integer", "max") => V::I(a(0).i()?.max(a(1).i()?)),
        ("java/lang/Integer", "min") => V::I(a(0).i()?.min(a(1).i()?)),
        ("java/lang/Integer", "sum") => V::I(a(0).i()?.wrapping_add(a(1).i()?)),
        ("java/lang/Integer", "hashCode") => a(0),
        ("java/lang/Integer", "toUnsignedLong") => V::J(i64::from(a(0).i()? as u32)),
        ("java/lang/Boolean", "hashCode") => V::I(if a(0).i()? != 0 { 1231 } else { 1237 }),
        ("java/lang/Boolean", "compare") => V::I((a(0).i()? != 0).cmp(&(a(1).i()? != 0)) as i32),
        ("java/lang/Boolean", "valueOf") if desc.starts_with("(Ljava/lang/String;") => {
            let t = if a(0) == V::N {
                String::new()
            } else {
                vm.str_of(a(0))?.to_lowercase()
            };
            boxed(vm, V::I(i32::from(t == "true")))
        }
        ("java/lang/Integer", "valueOf" | "parseInt")
            if desc.starts_with("(Ljava/lang/String;)") && name == "valueOf" =>
        {
            let t = vm.str_of(a(0))?;
            match t.trim().parse::<i32>() {
                Ok(n) => boxed(vm, V::I(n)),
                Err(_) => return Err(vm.throw("java/lang/NumberFormatException", &t)),
            }
        }
        ("java/lang/Boolean", "parseBoolean") => {
            let t = if a(0) == V::N {
                String::new()
            } else {
                vm.str_of(a(0))?.to_lowercase()
            };
            V::I(i32::from(t == "true"))
        }
        ("java/lang/Byte" | "java/lang/Short" | "java/lang/Character", "hashCode") => a(0),
        // Character classes for ASCII and Latin-1, as Java answers them there.
        ("java/lang/Character", "isISOControl") => {
            let c = a(0).i()?;
            V::I(i32::from(
                (0..=0x1f).contains(&c) || (0x7f..=0x9f).contains(&c),
            ))
        }
        ("java/lang/Character", "isDigit") => V::I(i32::from(
            char::from_u32(a(0).i()? as u32).is_some_and(|c| c.is_numeric()),
        )),
        ("java/lang/Character", "isLetter") => V::I(i32::from(
            char::from_u32(a(0).i()? as u32).is_some_and(char::is_alphabetic),
        )),
        ("java/lang/Character", "isLetterOrDigit") => V::I(i32::from(
            char::from_u32(a(0).i()? as u32).is_some_and(char::is_alphanumeric),
        )),
        ("java/lang/Character", "isWhitespace") => {
            let c = a(0).i()?;
            V::I(i32::from(
                matches!(c, 9..=13 | 28..=32)
                    || char::from_u32(c as u32).is_some_and(|ch| {
                        ch.is_whitespace() && c != 0xa0 && c != 0x2007 && c != 0x202f
                    }),
            ))
        }
        ("java/lang/Character", "isUpperCase") => V::I(i32::from(
            char::from_u32(a(0).i()? as u32).is_some_and(char::is_uppercase),
        )),
        ("java/lang/Character", "isLowerCase") => V::I(i32::from(
            char::from_u32(a(0).i()? as u32).is_some_and(char::is_lowercase),
        )),
        ("java/lang/Character", "toLowerCase") => V::I(
            char::from_u32(a(0).i()? as u32)
                .map_or(a(0).i()?, |c| c.to_lowercase().next().unwrap_or(c) as i32),
        ),
        ("java/lang/Character", "toUpperCase") => V::I(
            char::from_u32(a(0).i()? as u32)
                .map_or(a(0).i()?, |c| c.to_uppercase().next().unwrap_or(c) as i32),
        ),
        ("java/lang/Character", "digit") => {
            let radix = a(1).i()? as u32;
            V::I(
                char::from_u32(a(0).i()? as u32)
                    .and_then(|c| c.to_digit(radix))
                    .map_or(-1, |d| d as i32),
            )
        }
        ("java/lang/Character", "isSurrogate") => {
            V::I(i32::from((0xd800..=0xdfff).contains(&a(0).i()?)))
        }
        ("java/lang/Character", "isHighSurrogate") => {
            V::I(i32::from((0xd800..=0xdbff).contains(&a(0).i()?)))
        }
        ("java/lang/Character", "isLowSurrogate") => {
            V::I(i32::from((0xdc00..=0xdfff).contains(&a(0).i()?)))
        }
        ("java/lang/Character", "charCount") => V::I(if a(0).i()? >= 0x10000 { 2 } else { 1 }),
        ("java/lang/Character", "toString" | "valueOf")
            if desc.ends_with(")Ljava/lang/String;") =>
        {
            let text = char::from_u32(a(0).i()? as u32)
                .map(String::from)
                .unwrap_or_default();
            vm.string(&text)
        }
        ("java/lang/Character", "toChars") => {
            let mut buf = [0u16; 2];
            let units: Vec<V> = char::from_u32(a(0).i()? as u32)
                .map(|c| {
                    c.encode_utf16(&mut buf)
                        .iter()
                        .map(|&u| V::I(i32::from(u)))
                        .collect()
                })
                .unwrap_or_default();
            vm.alloc(Obj::Arr(units))
        }
        // No system properties are set: every property reads as absent.
        ("java/lang/System", "getProperty") if args.len() == 1 => V::N,
        // With a default: the default.
        ("java/lang/System", "getProperty") => a(1),
        ("java/lang/System", "getenv") => V::N,
        // Reflection by name: Mojang's and the libraries' classes are there, the JDK's internals are not.
        ("java/lang/Class", "forName") => {
            let dotted = vm.str_of(a(0))?;
            let slashed = dotted.replace('.', "/");
            if slashed.starts_with("sun/")
                || slashed.starts_with("jdk/")
                || vm.class(&slashed)?.is_none() && !slashed.starts_with("java/")
            {
                return Err(vm.throw("java/lang/ClassNotFoundException", &dotted));
            }
            vm.alloc(Obj::Nat(Nat::ClassRef(Rc::from(slashed))))
        }
        ("java/lang/Boolean", "getBoolean") => V::I(0),
        ("java/lang/Integer", "getInteger") => {
            if args.len() == 2 {
                a(1)
            } else {
                V::N
            }
        }
        ("java/util/Objects", "requireNonNull") => {
            if a(0) == V::N {
                return Err(vm.throw("java/lang/NullPointerException", "requireNonNull"));
            }
            a(0)
        }
        ("java/util/Objects", "requireNonNullElseGet") => {
            if a(0) == V::N {
                vm.call_function(a(1), "get", &[])?
            } else {
                a(0)
            }
        }
        ("java/util/Objects", "isNull") => V::I(i32::from(a(0) == V::N)),
        ("java/util/Objects", "nonNull") => V::I(i32::from(a(0) != V::N)),
        ("java/util/Objects", "toString") => {
            if a(0) == V::N {
                if args.len() == 2 {
                    a(1)
                } else {
                    vm.string("null")
                }
            } else {
                vm.invoke_virtual(
                    "java/lang/Object",
                    "toString",
                    "()Ljava/lang/String;",
                    vec![a(0)],
                )?
            }
        }
        ("java/util/Objects", "checkIndex") => {
            let (i, n) = (a(0).i()?, a(1).i()?);
            if i < 0 || i >= n {
                return Err(vm.throw("java/lang/IndexOutOfBoundsException", &i.to_string()));
            }
            V::I(i)
        }
        ("java/util/Objects", "requireNonNullElse") => {
            if a(0) == V::N {
                a(1)
            } else {
                a(0)
            }
        }
        ("java/util/Objects", "equals") => V::I(i32::from(equals(vm, a(0), a(1))?)),
        ("java/util/Objects", "hashCode") => {
            if a(0) == V::N {
                V::I(0)
            } else {
                vm.invoke_virtual("java/lang/Object", "hashCode", "()I", vec![a(0)])?
            }
        }
        (
            "java/util/List" | "com/google/common/collect/ImmutableList" | "java/util/Collections",
            "of" | "copyOf" | "emptyList" | "singletonList" | "unmodifiableList",
        )
        | ("com/google/common/collect/Lists", "newArrayList")
        | ("java/util/Arrays", "asList")
        | ("java/util/stream/Stream", "of") => {
            let items = if desc.starts_with("([L")
                || (desc.starts_with("(Ljava/util/Collection;")
                    || desc.starts_with("(Ljava/lang/Iterable;"))
            {
                elements(vm, a(0))?
            } else {
                args.to_vec()
            };
            if owner == "java/util/stream/Stream" {
                vm.alloc(Obj::Nat(Nat::Stream(items)))
            } else {
                new_list(vm, items)
            }
        }
        (
            "java/util/Set"
            | "com/google/common/collect/ImmutableSet"
            | "com/google/common/collect/Sets",
            "of" | "copyOf" | "newHashSet" | "newLinkedHashSet",
        ) => {
            let items = if desc.starts_with("([L")
                || desc.starts_with("(Ljava/util/Collection;")
                || desc.starts_with("(Ljava/lang/Iterable;")
            {
                elements(vm, a(0))?
            } else {
                args.to_vec()
            };
            if name == "newHashSet" {
                // Guava: a collection is copied (HashSet(Collection)); elements go in a set of Maps.capacity(n).
                let size = if desc.starts_with("([L") {
                    let n = items.len();
                    SetSize::Initial(if n < 3 {
                        n + 1
                    } else {
                        ((n as f32) / 0.75f32 + 1.0f32) as usize
                    })
                } else if desc.starts_with("()") {
                    SetSize::Default
                } else {
                    SetSize::Copy
                };
                new_hset(vm, items, size)?
            } else {
                new_lset(vm, items)?
            }
        }
        ("java/util/Collections", "emptySet") => new_lset(vm, Vec::new())?,
        ("java/util/Collections", "nCopies") => {
            let n = a(0).i()?.max(0) as usize;
            new_list(vm, vec![a(1); n])
        }
        ("java/util/Collections", "singleton") => new_lset(vm, vec![a(0)])?,
        ("java/util/Collections", "singletonMap") => new_lmap(vm, vec![(a(0), a(1))])?,
        ("java/util/Collections", "emptyIterator" | "emptyListIterator") => {
            vm.alloc(Obj::Nat(Nat::Iter {
                items: Vec::new(),
                at: 0,
            }))
        }
        ("java/util/Collections", "addAll") => {
            let items = if desc.contains("[Ljava") {
                elements(vm, a(1))?
            } else {
                args[1..].to_vec()
            };
            for item in items {
                vm.invoke_virtual(
                    "java/util/Collection",
                    "add",
                    "(Ljava/lang/Object;)Z",
                    vec![a(0), item],
                )?;
            }
            V::I(1)
        }
        ("java/util/Collections", "reverse") => {
            if let Obj::Nat(Nat::List(items)) = vm.obj_mut(a(0))? {
                items.reverse();
            }
            V::N
        }
        ("java/util/Collections", "sort") | ("java/util/List", "sort") => {
            let mut items = elements(vm, a(0))?;
            for i in 1..items.len() {
                let mut j = i;
                while j > 0 {
                    let c = if args.len() == 2 && a(1) != V::N {
                        vm.call_function(a(1), "compare", &[items[j - 1], items[j]])?
                            .i()?
                    } else {
                        java_compare(vm, items[j - 1], items[j])?
                    };
                    if c <= 0 {
                        break;
                    }
                    items.swap(j - 1, j);
                    j -= 1;
                }
            }
            if let Obj::Nat(Nat::List(slot)) = vm.obj_mut(a(0))? {
                *slot = items;
            }
            V::N
        }
        ("java/util/Collections", "frequency") => {
            let mut n = 0;
            for item in elements(vm, a(0))? {
                if equals(vm, item, a(1))? {
                    n += 1;
                }
            }
            V::I(n)
        }
        ("java/util/Collections", "max" | "min") => {
            let items = elements(vm, a(0))?;
            let mut best: Option<V> = None;
            for item in items {
                best = Some(match best {
                    None => item,
                    Some(b) => {
                        let c = if args.len() == 2 {
                            vm.call_function(a(1), "compare", &[item, b])?.i()?
                        } else {
                            java_compare(vm, item, b)?
                        };
                        if (name == "max" && c > 0) || (name == "min" && c < 0) {
                            item
                        } else {
                            b
                        }
                    }
                });
            }
            best.ok_or_else(|| vm.throw("java/util/NoSuchElementException", name))?
        }
        ("com/google/common/cache/CacheBuilder", "newBuilder") => vm.alloc(Obj::Nat(Nat::Fluent(
            "com/google/common/cache/CacheBuilder".into(),
        ))),
        ("com/google/common/cache/CacheLoader", "from") => a(0),
        // ImmutableSortedMap: in the keys' natural order (the state definitions' property names).
        ("com/google/common/collect/ImmutableSortedMap", "of") if args.is_empty() => {
            new_lmap(vm, Vec::new())?
        }
        ("com/google/common/collect/ImmutableSortedMap", "copyOf") if args.len() == 1 => {
            let mut pairs = map_entries(vm, a(0))?;
            let mut failed = None;
            // Insertion sort with the Java comparison: stable, and it needs the VM, which sort_by cannot borrow.
            for i in 1..pairs.len() {
                let mut j = i;
                while j > 0 {
                    match java_compare(vm, pairs[j - 1].0, pairs[j].0) {
                        Ok(c) if c > 0 => {
                            pairs.swap(j - 1, j);
                            j -= 1;
                        }
                        Ok(_) => break,
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
            }
            if let Some(e) = failed {
                return Err(e);
            }
            new_lmap(vm, pairs)?
        }
        // Lists.cartesianProduct: every combination, the last list varying fastest.
        ("com/google/common/collect/Lists", "cartesianProduct") => {
            let lists: Vec<Vec<V>> = {
                let outer = elements(vm, a(0))?;
                let mut lists = Vec::with_capacity(outer.len());
                for l in outer {
                    lists.push(elements(vm, l)?);
                }
                lists
            };
            let mut combos: Vec<Vec<V>> = vec![Vec::new()];
            for list in &lists {
                let mut next = Vec::with_capacity(combos.len() * list.len());
                for combo in &combos {
                    for &item in list {
                        let mut c = combo.clone();
                        c.push(item);
                        next.push(c);
                    }
                }
                combos = next;
            }
            let rows: Vec<V> = combos.into_iter().map(|c| new_list(vm, c)).collect();
            new_list(vm, rows)
        }
        ("com/google/common/collect/Iterables", "getOnlyElement") => {
            let items = elements(vm, a(0))?;
            match (items.len(), args.len()) {
                (1, _) => items[0],
                (0, 2) => a(1),
                _ => {
                    return Err(
                        vm.throw("java/lang/IllegalArgumentException", "expected one element")
                    );
                }
            }
        }
        ("com/google/common/collect/Iterables", "getFirst") => {
            elements(vm, a(0))?.first().copied().unwrap_or(a(1))
        }
        ("com/google/common/collect/Iterables", "getLast") => {
            let items = elements(vm, a(0))?;
            match items.last() {
                Some(&v) => v,
                None if args.len() == 2 => a(1),
                None => return Err(vm.throw("java/util/NoSuchElementException", "getLast")),
            }
        }
        ("com/google/common/collect/HashBiMap", "create") => new_lmap(vm, Vec::new())?,
        // Guava's list views, made eagerly: the tables read them once.
        ("com/google/common/collect/Lists", "transform")
        | ("com/google/common/collect/Collections2", "transform") => {
            let items = elements(vm, a(0))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(vm.call_function(a(1), "apply", &[item])?);
            }
            new_list(vm, out)
        }
        ("com/google/common/collect/Lists", "reverse") => {
            let mut items = elements(vm, a(0))?;
            items.reverse();
            new_list(vm, items)
        }
        ("com/google/common/collect/Lists", "partition") => {
            let items = elements(vm, a(0))?;
            let n = a(1).i()?.max(1) as usize;
            let parts: Vec<Vec<V>> = items.chunks(n).map(<[V]>::to_vec).collect();
            let lists: Vec<V> = parts.into_iter().map(|p| new_list(vm, p)).collect();
            new_list(vm, lists)
        }
        ("com/google/common/collect/Lists", "charactersOf") => {
            let text = vm.str_of(a(0))?;
            let items: Vec<V> = text
                .encode_utf16()
                .map(|u| boxed(vm, V::I(i32::from(u))))
                .collect();
            new_list(vm, items)
        }
        (
            "com/google/common/collect/Iterables" | "com/google/common/collect/Collections2",
            "filter",
        ) if desc.contains("Predicate") => {
            let items = elements(vm, a(0))?;
            let mut out = Vec::new();
            for item in items {
                if vm.call_function(a(1), "apply", &[item])?.i()? != 0 {
                    out.push(item);
                }
            }
            new_list(vm, out)
        }
        ("com/google/common/collect/Iterables", "transform") => {
            let items = elements(vm, a(0))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(vm.call_function(a(1), "apply", &[item])?);
            }
            new_list(vm, out)
        }
        ("com/google/common/collect/Iterables", "concat") => {
            let mut out = Vec::new();
            let parts = if args.len() == 1 && desc.starts_with("([") {
                elements(vm, a(0))?
            } else {
                args.to_vec()
            };
            for p in parts {
                out.extend(elements(vm, p)?);
            }
            new_list(vm, out)
        }
        ("com/google/common/collect/Iterables", "contains") => {
            let items = elements(vm, a(0))?;
            let mut found = false;
            for item in items {
                if equals(vm, item, a(1))? {
                    found = true;
                    break;
                }
            }
            V::I(i32::from(found))
        }
        ("com/google/common/collect/Iterables", "size") => V::I(elements(vm, a(0))?.len() as i32),
        ("com/google/common/collect/Iterables", "isEmpty") => {
            V::I(i32::from(elements(vm, a(0))?.is_empty()))
        }
        ("com/google/common/base/MoreObjects", "toStringHelper") => vm.alloc(Obj::Nat(Nat::Inert)),
        ("com/google/common/base/Suppliers", "memoize") => {
            vm.alloc(Obj::Nat(Nat::Memo(a(0), None)))
        }
        // ScopedValue: one thread, so a bound value is a slot set for the length of a run.
        ("java/lang/ScopedValue", "newInstance") => vm.alloc(Obj::Nat(Nat::Local(V::N))),
        ("java/lang/ScopedValue", "where") => vm.alloc(Obj::Nat(Nat::Scoped(vec![(a(0), a(1))]))),
        ("com/google/common/base/Suppliers", "ofInstance") => {
            let v = a(0);
            vm.alloc(Obj::Nat(Nat::Memo(V::N, Some(v))))
        }
        // A stream over a spliterator: drained at once with tryAdvance (or, for an iterator, hasNext/next).
        (
            "java/util/stream/StreamSupport",
            "stream" | "intStream" | "longStream" | "doubleStream",
        ) => {
            let is_iter = match vm.obj(a(0))? {
                Obj::Inst { class, .. } => {
                    let class = class.clone();
                    vm.is_a(&class, "com/google/common/collect/AbstractIterator")?
                        || vm.is_a(&class, "java/util/Iterator")?
                }
                _ => matches!(nat(vm, a(0))?, Some(Nat::Iter { .. })),
            };
            if is_iter {
                let mut items = Vec::new();
                while vm
                    .invoke_virtual("java/util/Iterator", "hasNext", "()Z", vec![a(0)])?
                    .i()?
                    != 0
                {
                    items.push(vm.invoke_virtual(
                        "java/util/Iterator",
                        "next",
                        "()Ljava/lang/Object;",
                        vec![a(0)],
                    )?);
                }
                return Ok(Some(vm.alloc(Obj::Nat(Nat::Stream(items)))));
            }
            let list = new_list(vm, Vec::new());
            let sink = vm.alloc(Obj::Nat(Nat::Lambda(Lambda {
                kind: 2,
                class: "java/util/function/Consumer".into(),
                name: "accept".into(),
                desc: "(Ljava/lang/Object;)V".into(),
                captured: vec![list],
                erased: "(Ljava/lang/Object;)V".into(),
            })));
            while vm
                .invoke_virtual(
                    "java/util/Spliterator",
                    "tryAdvance",
                    if name == "stream" {
                        "(Ljava/util/function/Consumer;)Z"
                    } else {
                        "(Ljava/lang/Object;)Z"
                    },
                    vec![a(0), sink],
                )?
                .i()?
                != 0
            {}
            let items = elements(vm, list)?;
            vm.alloc(Obj::Nat(Nat::Stream(items)))
        }
        ("com/google/common/collect/ImmutableMap", "toImmutableMap") if args.len() == 2 => {
            let supplier = vm.alloc(Obj::Nat(Nat::Lambda(Lambda {
                kind: 1,
                class: "java/util/LinkedHashMap".into(),
                name: "new".into(),
                desc: "()Ljava/util/Map;".into(),
                captured: Vec::new(),
                erased: "()Ljava/lang/Object;".into(),
            })));
            vm.alloc(Obj::Nat(Nat::Collector(Collector::ToMap(
                a(0),
                a(1),
                V::N,
                supplier,
            ))))
        }
        ("java/util/function/Function" | "java/util/function/UnaryOperator", "identity") => vm
            .alloc(Obj::Nat(Nat::Lambda(Lambda {
                kind: 0,
                class: "java/util/function/Function".into(),
                name: "identity".into(),
                desc: "(Ljava/lang/Object;)Ljava/lang/Object;".into(),
                captured: Vec::new(),
                erased: "(Ljava/lang/Object;)Ljava/lang/Object;".into(),
            }))),
        ("com/google/common/math/IntMath", "gcd") => {
            let (mut x, mut y) = (a(0).i()?.unsigned_abs(), a(1).i()?.unsigned_abs());
            while y != 0 {
                (x, y) = (y, x % y);
            }
            V::I(x as i32)
        }
        ("com/google/common/math/LongMath", "gcd") => {
            let (mut x, mut y) = (a(0).j()?.unsigned_abs(), a(1).j()?.unsigned_abs());
            while y != 0 {
                (x, y) = (y, x % y);
            }
            V::J(x as i64)
        }
        // Guava's DoubleMath.fuzzyEquals: within the tolerance, or the same (NaN included).
        ("com/google/common/math/DoubleMath", "fuzzyEquals") => {
            let (x, y, t) = (a(0).d()?, a(1).d()?, a(2).d()?);
            V::I(i32::from(
                (x - y).abs() <= t || x == y || (x.is_nan() && y.is_nan()),
            ))
        }
        ("com/google/common/math/DoubleMath", "fuzzyCompare") => {
            let (x, y, t) = (a(0).d()?, a(1).d()?, a(2).d()?);
            V::I(
                if (x - y).abs() <= t || x == y || (x.is_nan() && y.is_nan()) {
                    0
                } else if x < y {
                    -1
                } else if x > y {
                    1
                } else {
                    i32::from(x.is_nan()) - i32::from(y.is_nan())
                },
            )
        }
        ("com/google/common/math/IntMath", "isPowerOfTwo") => {
            let x = a(0).i()?;
            V::I(i32::from(x > 0 && x & (x - 1) == 0))
        }
        // Interners: every value is its own canonical copy (the tables compare tags with equals, not ==).
        ("com/google/common/collect/Interners", "newWeakInterner" | "newStrongInterner") => vm
            .alloc(Obj::Nat(Nat::Fluent(
                "com/google/common/collect/Interner".into(),
            ))),
        // Guava's Iterators, eagerly: the tables only walk them once.
        ("com/google/common/collect/Iterators", "transform") => {
            let items = elements(vm, a(0))?;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(vm.call_function(a(1), "apply", &[item])?);
            }
            vm.alloc(Obj::Nat(Nat::Iter { items: out, at: 0 }))
        }
        ("com/google/common/collect/Iterators", "filter") if desc.contains("Predicate") => {
            let items = elements(vm, a(0))?;
            let mut out = Vec::new();
            for item in items {
                if vm.call_function(a(1), "apply", &[item])?.i()? != 0 {
                    out.push(item);
                }
            }
            vm.alloc(Obj::Nat(Nat::Iter { items: out, at: 0 }))
        }
        ("com/google/common/collect/Iterators", "forArray") => {
            let items = elements(vm, a(0))?;
            vm.alloc(Obj::Nat(Nat::Iter { items, at: 0 }))
        }
        ("com/google/common/collect/Iterators", "concat") => {
            let mut out = Vec::new();
            for &it in args {
                out.extend(elements(vm, it)?);
            }
            vm.alloc(Obj::Nat(Nat::Iter { items: out, at: 0 }))
        }
        ("com/google/common/collect/Iterators", "size") => V::I(elements(vm, a(0))?.len() as i32),
        ("com/google/common/collect/Iterators", "emptyIterator") => vm.alloc(Obj::Nat(Nat::Iter {
            items: Vec::new(),
            at: 0,
        })),
        ("java/util/regex/Pattern", "compile") => {
            let p = vm.str_of(a(0))?;
            vm.alloc(Obj::Nat(Nat::Regex(p)))
        }
        ("java/util/regex/Pattern", "matches") => {
            let (p, t) = (vm.str_of(a(0))?, vm.str_of(a(1))?);
            V::I(i32::from(regex_full(&p, &t)?))
        }
        // Util.toMap(): Collectors.toMap(Map.Entry::getKey, Map.Entry::getValue).
        ("net/minecraft/util/Util", "toMap") => {
            let getter = |vm: &mut Vm, method: &str| {
                vm.alloc(Obj::Nat(Nat::Lambda(Lambda {
                    kind: 9,
                    class: "java/util/Map$Entry".into(),
                    name: method.into(),
                    desc: "()Ljava/lang/Object;".into(),
                    captured: Vec::new(),
                    erased: "(Ljava/lang/Object;)Ljava/lang/Object;".into(),
                })))
            };
            let k = getter(vm, "getKey");
            let v = getter(vm, "getValue");
            vm.alloc(Obj::Nat(Nat::Collector(Collector::ToMap(k, v, V::N, V::N))))
        }
        ("java/lang/ThreadLocal", "withInitial") => {
            let value = vm.call_function(a(0), "get", &[])?;
            vm.alloc(Obj::Nat(Nat::Local(value)))
        }
        // Sized constructors: the size is only a capacity hint.
        (
            "com/google/common/collect/Lists",
            "newArrayListWithExpectedSize"
            | "newArrayListWithCapacity"
            | "newLinkedList"
            | "newCopyOnWriteArrayList",
        ) if desc.starts_with("(I)") || desc.starts_with("()") => new_list(vm, Vec::new()),
        (
            "com/google/common/collect/Sets",
            "newHashSetWithExpectedSize" | "newIdentityHashSet" | "newConcurrentHashSet",
        ) => new_hset(vm, Vec::new(), SetSize::Default)?,
        ("com/google/common/collect/Sets", "newLinkedHashSetWithExpectedSize") => {
            new_lset(vm, Vec::new())?
        }
        (
            "com/google/common/collect/Maps",
            "newHashMapWithExpectedSize" | "newIdentityHashMap" | "newConcurrentMap",
        ) => vm.alloc(Obj::Nat(Nat::HMap(JMap::new()))),
        ("com/google/common/collect/Maps", "newLinkedHashMapWithExpectedSize") => {
            new_lmap(vm, Vec::new())?
        }
        // Views and wrappers: the same collection, read the same way.
        (
            "java/util/Collections",
            "unmodifiableSet"
            | "unmodifiableCollection"
            | "unmodifiableList"
            | "unmodifiableSortedSet"
            | "synchronizedMap"
            | "synchronizedList"
            | "synchronizedSet",
        ) => a(0),
        ("java/util/Collections", "emptyMap" | "unmodifiableMap") => {
            let pairs = if args.is_empty() {
                Vec::new()
            } else {
                map_entries(vm, a(0))?
            };
            new_lmap(vm, pairs)?
        }
        ("com/google/common/collect/Maps", "newHashMap") => {
            let pairs = if args.is_empty() {
                Vec::new()
            } else {
                map_entries(vm, a(0))?
            };
            new_hmap(vm, pairs)?
        }
        ("com/google/common/collect/Maps", "newEnumMap") => {
            let pairs = if desc.starts_with("(Ljava/util/Map;") {
                map_entries(vm, a(0))?
            } else {
                Vec::new()
            };
            let mut entries = Vec::new();
            for (k, v) in pairs {
                let (key, _) = key_of(vm, k)?;
                emap_put(&mut entries, key, k, v);
            }
            vm.alloc(Obj::Nat(Nat::EMap(entries)))
        }
        ("com/google/common/collect/Maps", "newLinkedHashMap") => {
            let pairs = if args.is_empty() {
                Vec::new()
            } else {
                map_entries(vm, a(0))?
            };
            new_lmap(vm, pairs)?
        }
        ("java/util/Map" | "com/google/common/collect/ImmutableMap", "of" | "copyOf") => {
            let pairs = if name == "copyOf" {
                map_entries(vm, a(0))?
            } else {
                args.chunks(2).map(|p| (p[0], p[1])).collect()
            };
            new_lmap(vm, pairs)?
        }
        (
            "com/google/common/collect/ImmutableMap"
            | "com/google/common/collect/ImmutableBiMap"
            | "com/google/common/collect/ImmutableSortedMap",
            "builder" | "builderWithExpectedSize",
        ) => vm.alloc(Obj::Nat(Nat::MapBuilder(Vec::new()))),
        ("com/google/common/collect/ImmutableList", "builder" | "builderWithExpectedSize") => {
            vm.alloc(Obj::Nat(Nat::ListBuilder(Vec::new())))
        }
        ("java/util/EnumSet", "of" | "copyOf") => {
            let items = if desc.starts_with("(Ljava/util/Collection;") {
                elements(vm, a(0))?
            } else if desc.contains("[L") {
                let mut items = vec![a(0)];
                items.extend(elements(vm, args[args.len() - 1])?);
                items
            } else {
                args.to_vec()
            };
            let (class, bits) = enum_set(vm, &items)?;
            vm.alloc(Obj::Nat(Nat::EnumSet { class, bits }))
        }
        ("java/util/EnumSet", "noneOf" | "allOf") => {
            let class = match nat(vm, a(0))? {
                Some(Nat::ClassRef(c)) => c,
                _ => DIRECTION.into(),
            };
            let count = if &*class == AXIS { 3 } else { 6 };
            let bits = if name == "allOf" {
                (1u64 << count) - 1
            } else {
                0
            };
            vm.alloc(Obj::Nat(Nat::EnumSet { class, bits }))
        }
        ("java/util/EnumSet", "complementOf") => match nat(vm, a(0))? {
            Some(Nat::EnumSet { class, bits }) => {
                let count = if &*class == AXIS { 3 } else { 6 };
                vm.alloc(Obj::Nat(Nat::EnumSet {
                    class,
                    bits: !bits & ((1u64 << count) - 1),
                }))
            }
            _ => return Err(fatal("complementOf of something other than an EnumSet")),
        },
        ("java/util/Arrays", "fill") => {
            let value = args[args.len() - 1];
            // fill(array, value) or fill(array, from, to, value)
            let range = if args.len() == 4 {
                Some((a(1).i()?.max(0) as usize, a(2).i()?.max(0) as usize))
            } else {
                None
            };
            if let Obj::Arr(items) = vm.obj_mut(a(0))? {
                let (from, to) = range.unwrap_or((0, items.len()));
                for item in items.iter_mut().take(to).skip(from) {
                    *item = value;
                }
            }
            V::N
        }
        ("java/lang/System", "arraycopy") => {
            let (from, to, n) = (
                a(1).i()?.max(0) as usize,
                a(3).i()?.max(0) as usize,
                a(4).i()?.max(0) as usize,
            );
            let part: Vec<V> = match vm.obj(a(0))? {
                Obj::Arr(items) => items
                    .get(from..from + n)
                    .ok_or_else(|| fatal("arraycopy out of bounds"))?
                    .to_vec(),
                _ => return Err(fatal("arraycopy of something other than an array")),
            };
            if let Obj::Arr(items) = vm.obj_mut(a(2))? {
                items
                    .get_mut(to..to + n)
                    .ok_or_else(|| fatal("arraycopy out of bounds"))?
                    .copy_from_slice(&part);
            }
            V::N
        }
        ("java/util/Arrays", "copyOf") => {
            let n = a(1).i()?.max(0) as usize;
            let mut items = match vm.obj(a(0))? {
                Obj::Arr(items) => items.clone(),
                _ => return Err(fatal("copyOf of something other than an array")),
            };
            // The padding is the element type's zero; copies only grow arrays of references or of numbers.
            let zero = match items.first() {
                Some(V::I(_)) => V::I(0),
                Some(V::J(_)) => V::J(0),
                Some(V::F(_)) => V::F(0.0),
                Some(V::D(_)) => V::D(0.0),
                _ => V::N,
            };
            items.resize(n, zero);
            vm.alloc(Obj::Arr(items))
        }
        ("java/util/Arrays", "copyOfRange") => {
            let (from, to) = (a(1).i()?.max(0) as usize, a(2).i()?.max(0) as usize);
            let items = match vm.obj(a(0))? {
                Obj::Arr(items) => items.get(from..to.min(items.len())).unwrap_or(&[]).to_vec(),
                _ => return Err(fatal("copyOfRange of something other than an array")),
            };
            vm.alloc(Obj::Arr(items))
        }
        ("java/util/Arrays", "stream") => {
            let items = elements(vm, a(0))?;
            vm.alloc(Obj::Nat(Nat::Stream(items)))
        }
        ("java/util/stream/Collectors", "toList" | "toUnmodifiableList")
        | ("com/google/common/collect/ImmutableList", "toImmutableList") => {
            vm.alloc(Obj::Nat(Nat::Collector(Collector::ToList)))
        }
        ("com/google/common/collect/ImmutableSet", "toImmutableSet") => {
            vm.alloc(Obj::Nat(Nat::Collector(Collector::ToSet)))
        }
        ("java/util/stream/Collectors", "toSet") => {
            vm.alloc(Obj::Nat(Nat::Collector(Collector::ToSet)))
        }
        ("java/util/stream/Collectors", "toMap") => {
            let merge = args.get(2).copied().unwrap_or(V::N);
            let supplier = args.get(3).copied().unwrap_or(V::N);
            vm.alloc(Obj::Nat(Nat::Collector(Collector::ToMap(
                a(0),
                a(1),
                merge,
                supplier,
            ))))
        }
        ("java/util/stream/Collectors", "joining") => {
            let sep = if args.is_empty() {
                Rc::from("")
            } else {
                vm.str_of(a(0))?
            };
            vm.alloc(Obj::Nat(Nat::Collector(Collector::Joining(sep))))
        }
        ("java/util/stream/IntStream", "range" | "rangeClosed") => {
            let (from, to) = (a(0).i()?, a(1).i()?);
            let end = if name == "range" { to } else { to + 1 };
            let items = (from..end).map(V::I).collect();
            vm.alloc(Obj::Nat(Nat::Stream(items)))
        }
        ("java/util/Optional", "of" | "ofNullable") => {
            vm.alloc(Obj::Nat(Nat::Opt((a(0) != V::N).then_some(a(0)))))
        }
        ("java/util/Optional", "empty") => vm.alloc(Obj::Nat(Nat::Opt(None))),
        ("java/lang/Enum", "valueOf") => {
            let class = match nat(vm, a(0))? {
                Some(Nat::ClassRef(c)) => c,
                _ => return Err(fatal("Enum.valueOf of an unknown class")),
            };
            let wanted = vm.str_of(a(1))?;
            let values = vm.get_static(&class, "$VALUES")?;
            for v in elements(vm, values)? {
                let name = vm.field(v, "$name")?;
                if *vm.str_of(name)? == *wanted {
                    return Ok(Some(v));
                }
            }
            return Err(vm.throw("java/lang/IllegalArgumentException", &wanted));
        }
        // A library class whose jar is loaded runs from it.
        _ if !owner.starts_with("java/")
            && !is_native_class(owner)
            && vm.class(owner)?.is_some() =>
        {
            return Ok(None);
        }
        _ if owner.starts_with("java/")
            || owner.starts_with("com/google/")
            || owner.starts_with("it/unimi/")
            || owner.starts_with("org/joml/")
            || is_native_class(owner) =>
        {
            return Err(fatal(format!("native static {owner}.{name}{desc}")));
        }
        _ => return Ok(None),
    };
    Ok(Some(v))
}

fn math(name: &str, desc: &str, args: &[V]) -> Res<V> {
    use horizon_core::jmath;
    let a = |i: usize| args[i];
    Ok(match (name, desc) {
        ("sin", _) => V::D(jmath::sin(a(0).d()?)),
        ("cos", _) => V::D(jmath::cos(a(0).d()?)),
        ("tan", _) => V::D(jmath::tan(a(0).d()?)),
        ("exp", _) => V::D(jmath::exp(a(0).d()?)),
        ("log", _) => V::D(jmath::log(a(0).d()?)),
        ("log10", _) => V::D(jmath::log10(a(0).d()?)),
        ("pow", _) => V::D(jmath::pow(a(0).d()?, a(1).d()?)),
        ("cbrt", _) => V::D(jmath::cbrt(a(0).d()?)),
        ("atan2", _) => V::D(jmath::atan2(a(0).d()?, a(1).d()?)),
        ("atan", _) => V::D(jmath::atan(a(0).d()?)),
        ("asin", _) => V::D(jmath::asin(a(0).d()?)),
        ("acos", _) => V::D(jmath::acos(a(0).d()?)),
        ("hypot", _) => V::D(jmath::hypot(a(0).d()?, a(1).d()?)),
        ("round", "(D)J") => V::J(jmath::round(a(0).d()?)),
        ("floorDiv", "(II)I") => V::I(
            a(0).i()?.div_euclid(a(1).i()?)
                - i32::from(a(1).i()? < 0 && a(0).i()?.rem_euclid(a(1).i()?) != 0),
        ),
        ("floorMod", "(II)I") => {
            let (x, y) = (a(0).i()?, a(1).i()?);
            V::I(((x % y) + y) % y)
        }
        ("clamp", "(FFF)F") => V::F(java_min_f(java_max_f(a(0).f()?, a(1).f()?), a(2).f()?)),
        ("clamp", "(JII)I") => {
            V::I(a(0).j()?.clamp(i64::from(a(1).i()?), i64::from(a(2).i()?)) as i32)
        }
        ("fma", "(FFF)F") => V::F(a(0).f()?.mul_add(a(1).f()?, a(2).f()?)),
        ("sqrt", _) => V::D(a(0).d()?.sqrt()),
        ("toRadians", _) => V::D(a(0).d()? * 0.017_453_292_519_943_295),
        ("toDegrees", _) => V::D(a(0).d()? * 57.295_779_513_082_32),
        ("floor", _) => V::D(a(0).d()?.floor()),
        ("ceil", _) => V::D(a(0).d()?.ceil()),
        ("abs", "(F)F") => V::F(a(0).f()?.abs()),
        ("abs", "(D)D") => V::D(a(0).d()?.abs()),
        ("abs", "(I)I") => V::I(a(0).i()?.wrapping_abs()),
        ("abs", "(J)J") => V::J(a(0).j()?.wrapping_abs()),
        ("max", "(JJ)J") => V::J(a(0).j()?.max(a(1).j()?)),
        ("min", "(JJ)J") => V::J(a(0).j()?.min(a(1).j()?)),
        ("max", "(DD)D") => V::D(if a(0).d()?.is_nan() || a(1).d()?.is_nan() {
            f64::NAN
        } else {
            a(0).d()?.max(a(1).d()?)
        }),
        ("min", "(DD)D") => V::D(if a(0).d()?.is_nan() || a(1).d()?.is_nan() {
            f64::NAN
        } else {
            a(0).d()?.min(a(1).d()?)
        }),
        ("floorDiv", "(JJ)J") => {
            let (x, y) = (a(0).j()?, a(1).j()?);
            let q = x.wrapping_div(y);
            V::J(if (x % y != 0) && ((x < 0) != (y < 0)) {
                q - 1
            } else {
                q
            })
        }
        ("floorMod", "(JJ)J") => {
            let (x, y) = (a(0).j()?, a(1).j()?);
            V::J(((x % y) + y) % y)
        }
        ("floorMod", "(JI)I") => {
            let (x, y) = (a(0).j()?, i64::from(a(1).i()?));
            V::I((((x % y) + y) % y) as i32)
        }
        ("signum", "(D)D") => V::D(if a(0).d()? == 0.0 || a(0).d()?.is_nan() {
            a(0).d()?
        } else {
            a(0).d()?.signum()
        }),
        ("signum", "(F)F") => V::F(if a(0).f()? == 0.0 || a(0).f()?.is_nan() {
            a(0).f()?
        } else {
            a(0).f()?.signum()
        }),
        ("addExact", "(II)I") => V::I(a(0).i()?.wrapping_add(a(1).i()?)),
        ("multiplyExact", "(II)I") => V::I(a(0).i()?.wrapping_mul(a(1).i()?)),
        ("toIntExact", "(J)I") => V::I(a(0).j()? as i32),
        ("rint", _) => V::D(a(0).d()?.round_ties_even()),
        ("max", "(FF)F") => V::F(java_max_f(a(0).f()?, a(1).f()?)),
        ("min", "(FF)F") => V::F(java_min_f(a(0).f()?, a(1).f()?)),
        ("max", "(II)I") => V::I(a(0).i()?.max(a(1).i()?)),
        ("min", "(II)I") => V::I(a(0).i()?.min(a(1).i()?)),
        ("max", "(DD)D") => V::D(if a(0).d()?.is_nan() || a(1).d()?.is_nan() {
            f64::NAN
        } else {
            a(0).d()?.max(a(1).d()?)
        }),
        ("min", "(DD)D") => V::D(if a(0).d()?.is_nan() || a(1).d()?.is_nan() {
            f64::NAN
        } else {
            a(0).d()?.min(a(1).d()?)
        }),
        ("round", "(F)I") => V::I(jmath::round_f32(a(0).f()?)),
        ("signum", "(F)F") => {
            let f = a(0).f()?;
            V::F(if f == 0.0 || f.is_nan() {
                f
            } else {
                f.signum()
            })
        }
        _ => return Err(fatal(format!("native Math.{name}{desc}"))),
    })
}

/// String.format for the few patterns model code uses: %s and %d.
fn java_format(vm: &mut Vm, format: &str, values: &[V]) -> Res<String> {
    let mut out = String::new();
    let mut next = 0;
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('s' | 'd') => {
                let v = unbox(vm, *values.get(next).unwrap_or(&V::N))?;
                next += 1;
                out.push_str(&to_text(vm, v, b'L')?);
            }
            other => return Err(fatal(format!("String.format %{other:?}"))),
        }
    }
    Ok(out)
}

pub fn equals(vm: &mut Vm, a: V, b: V) -> Res<bool> {
    if a == b {
        return Ok(true);
    }
    if a == V::N || b == V::N {
        return Ok(false);
    }
    let (ka, _) = key_of(vm, a)?;
    let (kb, _) = key_of(vm, b)?;
    if !matches!(ka, Key::Ref(_)) || !matches!(kb, Key::Ref(_)) {
        return Ok(ka == kb);
    }
    let r = vm.invoke_virtual(
        "java/lang/Object",
        "equals",
        "(Ljava/lang/Object;)Z",
        vec![a, b],
    )?;
    Ok(r.i()? != 0)
}

// ---- constructors -----------------------------------------------------------------------------------------

pub fn construct(vm: &mut Vm, class: &str, desc: &str, args: &[V]) -> Res<Obj> {
    if is_inert_library(class) {
        return Ok(Obj::Nat(Nat::Inert));
    }
    let simple = class.rsplit('/').next().unwrap_or(class);
    Ok(match simple {
        "Object" => Obj::Nat(Nat::Object),
        "ArrayList" | "LinkedList" | "ObjectArrayList" => {
            let items = match args.first() {
                Some(&v @ V::R(_)) => elements(vm, v)?,
                _ => Vec::new(),
            };
            Obj::Nat(Nat::List(items))
        }
        "HashMap" => match args.first() {
            // new HashMap<>(map): the copy constructor, sized by putMapEntries.
            Some(&v @ V::R(_)) => {
                let pairs = map_entries(vm, v)?;
                let made = new_hmap(vm, pairs)?;
                take(vm, made)?
            }
            // new HashMap<>(initialCapacity[, loadFactor]).
            Some(V::I(n)) => Obj::Nat(Nat::HMap(JMap::with_initial((*n).max(0) as usize))),
            _ => Obj::Nat(Nat::HMap(JMap::new())),
        },
        // fastutil's and the JDK's hash maps whose order the tables never observe.
        "IdentityHashMap"
        | "WeakHashMap"
        | "ConcurrentHashMap"
        | "Reference2IntOpenHashMap"
        | "Object2IntOpenHashMap"
        | "Reference2ObjectOpenHashMap"
        | "Object2ObjectOpenHashMap"
        | "Int2ObjectOpenHashMap"
        | "Reference2IntMap"
        | "Object2IntMap" => Obj::Nat(Nat::HMap(JMap::new())),
        "LinkedHashMap"
        | "Object2ObjectArrayMap"
        | "Object2ObjectLinkedOpenHashMap"
        | "TreeMap" => {
            let pairs = match args.first() {
                Some(&v @ V::R(_)) => map_entries(vm, v)?,
                _ => Vec::new(),
            };
            let made = new_lmap(vm, pairs)?;
            take(vm, made)?
        }
        "EnumMap" => {
            let pairs = match args.first() {
                Some(&v @ V::R(_)) if !matches!(nat(vm, v)?, Some(Nat::ClassRef(_))) => {
                    map_entries(vm, v)?
                }
                _ => Vec::new(),
            };
            let mut entries = Vec::new();
            for (k, v) in pairs {
                let (key, _) = key_of(vm, k)?;
                emap_put(&mut entries, key, k, v);
            }
            Obj::Nat(Nat::EMap(entries))
        }
        "HashSet" => {
            let (items, size) = match args.first() {
                Some(&v @ V::R(_)) => (elements(vm, v)?, SetSize::Copy),
                Some(V::I(n)) => (Vec::new(), SetSize::Initial((*n).max(0) as usize)),
                _ => (Vec::new(), SetSize::Default),
            };
            let made = new_hset(vm, items, size)?;
            take(vm, made)?
        }
        "LinkedHashSet" => {
            let items = match args.first() {
                Some(&v @ V::R(_)) => elements(vm, v)?,
                _ => Vec::new(),
            };
            let made = new_lset(vm, items)?;
            take(vm, made)?
        }
        "Vector3f" => Obj::Nat(Nat::Vec3(match desc {
            "(FFF)V" => [args[0].f()?, args[1].f()?, args[2].f()?],
            "(F)V" => [args[0].f()?; 3],
            "()V" => [0.0; 3],
            _ => vec3(vm, args[0])?,
        })),
        "String" if class == "java/lang/String" => {
            let units: Vec<u16> = match desc {
                "()V" => Vec::new(),
                "(Ljava/lang/String;)V" => vm.str_of(args[0])?.encode_utf16().collect(),
                "([C)V" | "([CII)V" => {
                    let chars = elements(vm, args[0])?;
                    let (from, n) = if desc == "([CII)V" {
                        (args[1].i()?.max(0) as usize, args[2].i()?.max(0) as usize)
                    } else {
                        (0, chars.len())
                    };
                    let mut out = Vec::with_capacity(n);
                    for v in chars.iter().skip(from).take(n) {
                        out.push(v.i()? as u16);
                    }
                    out
                }
                _ => return Err(fatal(format!("native constructor {class}{desc}"))),
            };
            Obj::Str(Rc::from(String::from_utf16_lossy(&units)))
        }
        "StringBuilder" | "StringBuffer" => Obj::Nat(Nat::Sb(match args.first() {
            Some(&v @ V::R(_)) => vm.str_of(v)?.to_string(),
            _ => String::new(),
        })),
        _ if simple.ends_with("$Builder") && class.contains("ImmutableMap") => {
            Obj::Nat(Nat::MapBuilder(Vec::new()))
        }
        _ if simple.ends_with("$Builder")
            && (class.contains("ImmutableList") || class.contains("ImmutableSet")) =>
        {
            Obj::Nat(Nat::ListBuilder(Vec::new()))
        }
        "MapMaker" => Obj::Nat(Nat::Fluent(class.into())),
        // References never clear: there is no collector here.
        "WeakReference" | "SoftReference" => {
            Obj::Nat(Nat::Memo(V::N, Some(args.first().copied().unwrap_or(V::N))))
        }
        "BitSet" => Obj::Nat(Nat::Bits(Vec::new())),
        _ if simple.ends_with("Exception") || simple.ends_with("Error") => {
            let mut fields = std::collections::HashMap::new();
            fields.insert(
                Rc::from("detailMessage"),
                args.first().copied().unwrap_or(V::N),
            );
            Obj::Inst {
                class: class.into(),
                fields,
            }
        }
        _ => return Err(fatal(format!("native constructor {class}{desc}"))),
    })
}

/// Moves a freshly made object out of its heap slot (the caller puts it in the slot of the `new`).
fn take(vm: &mut Vm, v: V) -> Res<Obj> {
    Ok(std::mem::replace(vm.obj_mut(v)?, Obj::Nat(Nat::Object)))
}

fn vec3(vm: &Vm, v: V) -> Res<[f32; 3]> {
    match nat(vm, v)? {
        Some(Nat::Vec3(x)) => Ok(x),
        _ => Err(fatal("expected a Vector3f")),
    }
}

/// A special call that is not to a jar method: a library superclass's constructor, or Object's methods.
pub fn call_special(vm: &mut Vm, owner: &str, name: &str, desc: &str, args: &[V]) -> Res<V> {
    match (owner, name) {
        ("java/lang/Enum", "<init>") => {
            if let Obj::Inst { fields, .. } = vm.obj_mut(args[0])? {
                fields.insert("$name".into(), args[1]);
                fields.insert("$ordinal".into(), args[2]);
            }
            Ok(V::N)
        }
        (_, "<init>")
            if owner.ends_with("Exception")
                || owner.ends_with("Error")
                || owner == "java/lang/Throwable" =>
        {
            let message = args.get(1).copied().unwrap_or(V::N);
            if let Obj::Inst { fields, .. } = vm.obj_mut(args[0])? {
                fields.insert("detailMessage".into(), message);
            }
            Ok(V::N)
        }
        (_, "<init>") => Ok(V::N),
        _ => object_method(vm, name, desc, args),
    }
}

// ---- virtual calls ----------------------------------------------------------------------------------------

pub fn call_virtual(vm: &mut Vm, owner: &str, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let recv = args[0];
    match vm.obj(recv)? {
        Obj::Str(s) => {
            let s = s.clone();
            string_method(vm, &s, name, desc, args)
        }
        Obj::Arr(items) => match name {
            "clone" => {
                let items = items.clone();
                Ok(vm.alloc(Obj::Arr(items)))
            }
            _ => object_method(vm, name, desc, args),
        },
        Obj::Inst { .. } => object_method(vm, name, desc, args),
        Obj::Blank(class) => Err(fatal(format!("{name} on an unconstructed {class}"))),
        Obj::Nat(n) => {
            let n = n.clone();
            nat_method(vm, n, owner, name, desc, args)
        }
    }
}

fn object_method(vm: &mut Vm, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let recv = args[0];
    let class = match vm.obj(recv)? {
        Obj::Inst { class, .. } => class.clone(),
        _ => Rc::from("java/lang/Object"),
    };
    let is_enum = vm.is_a(&class, "java/lang/Enum")?;
    Ok(match name {
        "hashCode" => V::I(match recv {
            V::R(r) => r as i32,
            _ => 0,
        }),
        "equals" => V::I(i32::from(recv == args[1])),
        "ordinal" if is_enum => vm.field(recv, "$ordinal")?,
        "name" | "toString" if is_enum => vm.field(recv, "$name")?,
        "compareTo" if is_enum => {
            let a = vm.field(recv, "$ordinal")?.i()?;
            let b = vm.field(args[1], "$ordinal")?.i()?;
            V::I(a - b)
        }
        "getDeclaringClass" | "getClass" => vm.alloc(Obj::Nat(Nat::ClassRef(class))),
        "getMessage" | "getLocalizedMessage" => vm.field(recv, "detailMessage").unwrap_or(V::N),
        // Throwable's own methods, for exceptions of the JDK.
        "initCause" => {
            if let Obj::Inst { fields, .. } = vm.obj_mut(recv)? {
                fields.insert(Rc::from("cause"), args[1]);
            }
            recv
        }
        "getCause" => vm.field(recv, "cause").unwrap_or(V::N),
        "fillInStackTrace" => recv,
        "addSuppressed" | "printStackTrace" | "setStackTrace" => V::N,
        "getStackTrace" | "getSuppressed" => vm.alloc(Obj::Arr(Vec::new())),
        "notify" | "notifyAll" | "wait" => V::N,
        // Guava's AbstractIterator: the subclass's computeNext() gives each element, endOfData() ends them.
        "endOfData" => {
            if let Obj::Inst { fields, .. } = vm.obj_mut(recv)? {
                fields.insert(Rc::from("$ai_end"), V::I(1));
            }
            V::N
        }
        "hasNext" | "next" | "peek"
            if vm.is_a(&class, "com/google/common/collect/AbstractIterator")? =>
        {
            let ready = vm.field(recv, "$ai_ready").ok() == Some(V::I(1));
            if !ready && vm.field(recv, "$ai_end").ok() != Some(V::I(1)) {
                let item =
                    vm.invoke_virtual(&class, "computeNext", "()Ljava/lang/Object;", vec![recv])?;
                if let Obj::Inst { fields, .. } = vm.obj_mut(recv)? {
                    if fields.get("$ai_end") != Some(&V::I(1)) {
                        fields.insert(Rc::from("$ai_item"), item);
                        fields.insert(Rc::from("$ai_ready"), V::I(1));
                    }
                }
            }
            let has = vm.field(recv, "$ai_ready").ok() == Some(V::I(1));
            match name {
                "hasNext" => V::I(i32::from(has)),
                _ if !has => return Err(vm.throw("java/util/NoSuchElementException", name)),
                "peek" => vm.field(recv, "$ai_item")?,
                _ => {
                    let item = vm.field(recv, "$ai_item")?;
                    if let Obj::Inst { fields, .. } = vm.obj_mut(recv)? {
                        fields.insert(Rc::from("$ai_ready"), V::I(0));
                    }
                    item
                }
            }
        }
        // SequencedCollection's defaults (Java 21), for collections compiled before them.
        "getFirst" | "getLast" | "removeFirst" | "removeLast" if args.len() == 1 => {
            let size = vm
                .invoke_virtual("java/util/List", "size", "()I", vec![recv])?
                .i()?;
            if size == 0 {
                return Err(vm.throw("java/util/NoSuchElementException", name));
            }
            let i = if name.ends_with("First") { 0 } else { size - 1 };
            let method = if name.starts_with("get") {
                "get"
            } else {
                "remove"
            };
            vm.invoke_virtual(
                "java/util/List",
                method,
                "(I)Ljava/lang/Object;",
                vec![recv, V::I(i)],
            )?
        }
        "toString" => {
            let text = format!(
                "{}@{:x}",
                class.replace('/', "."),
                match recv {
                    V::R(r) => r,
                    _ => 0,
                }
            );
            vm.string(&text)
        }
        _ if inherits_inert(vm, &class)? => inert_result(vm, desc),
        _ => return Err(fatal(format!("method {class}.{name}{desc} not found"))),
    })
}

fn string_method(vm: &mut Vm, s: &Rc<str>, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let arg_str = |vm: &Vm, i: usize| vm.str_of(args[i]);
    Ok(match name {
        "toString" | "intern" | "strip" if args.len() == 1 && name != "strip" => args[0],
        "length" => V::I(s.encode_utf16().count() as i32),
        "trim" => {
            let text = s.trim_matches(|c: char| c <= ' ').to_owned();
            vm.string(&text)
        }
        "strip" | "stripLeading" | "stripTrailing" => {
            let text = match name {
                "strip" => s.trim(),
                "stripLeading" => s.trim_start(),
                _ => s.trim_end(),
            }
            .to_owned();
            vm.string(&text)
        }
        "isBlank" => V::I(i32::from(s.trim().is_empty())),
        "equalsIgnoreCase" => {
            let other = if args[1] == V::N {
                None
            } else {
                Some(arg_str(vm, 1)?)
            };
            V::I(i32::from(
                other.is_some_and(|o| o.to_lowercase() == s.to_lowercase()),
            ))
        }
        "lastIndexOf" if desc.starts_with("(Ljava/lang/String;)") => {
            let needle = arg_str(vm, 1)?;
            V::I(
                s.rfind(&*needle)
                    .map_or(-1, |b| s[..b].encode_utf16().count() as i32),
            )
        }
        "lastIndexOf" if desc.starts_with("(I)") => {
            let c = char::from_u32(args[1].i()? as u32).unwrap_or('\0');
            V::I(
                s.rfind(c)
                    .map_or(-1, |b| s[..b].encode_utf16().count() as i32),
            )
        }
        "split"
            if !arg_str(vm, 1)?.contains([
                '\\', '[', ']', '(', ')', '{', '}', '.', '*', '+', '?', '^', '$', '|',
            ]) =>
        {
            // String.split with a plain separator: trailing empty parts are dropped, as Java does.
            let sep = arg_str(vm, 1)?;
            let mut parts: Vec<String> = if sep.is_empty() {
                s.chars().map(String::from).collect()
            } else {
                s.split(&*sep).map(str::to_owned).collect()
            };
            while parts.len() > 1 && parts.last().is_some_and(String::is_empty) {
                parts.pop();
            }
            let items: Vec<V> = parts.iter().map(|p| vm.string(p)).collect();
            vm.alloc(Obj::Arr(items))
        }
        "toCharArray" => {
            let items: Vec<V> = s.encode_utf16().map(|c| V::I(i32::from(c))).collect();
            vm.alloc(Obj::Arr(items))
        }
        "chars" => {
            let items: Vec<V> = s.encode_utf16().map(|c| V::I(i32::from(c))).collect();
            vm.alloc(Obj::Nat(Nat::Stream(items)))
        }
        "repeat" => {
            let text = s.repeat(args[1].i()?.max(0) as usize);
            vm.string(&text)
        }
        "codePointAt" => {
            let units: Vec<u16> = s.encode_utf16().collect();
            let i = args[1].i()?.max(0) as usize;
            let cp = char::decode_utf16(units.get(i..).unwrap_or(&[]).iter().copied())
                .next()
                .and_then(Result::ok)
                .map_or_else(|| units.get(i).map_or(0, |&u| i32::from(u)), |c| c as i32);
            V::I(cp)
        }
        "matches" => {
            let p = arg_str(vm, 1)?;
            V::I(i32::from(regex_full(&p, s)?))
        }
        "isEmpty" => V::I(i32::from(s.is_empty())),
        "hashCode" => V::I(java_hash(s)),
        "equals" => {
            let other = args[1];
            let same = match vm.obj(other) {
                Ok(Obj::Str(t)) => **t == **s,
                _ => false,
            };
            V::I(i32::from(same))
        }
        "charAt" => {
            let units: Vec<u16> = s.encode_utf16().collect();
            let i = args[1].i()?;
            match units.get(i as usize) {
                Some(&u) if i >= 0 => V::I(i32::from(u)),
                _ => return Err(vm.throw("java/lang/StringIndexOutOfBoundsException", "")),
            }
        }
        "startsWith" => V::I(i32::from(s.starts_with(&*arg_str(vm, 1)?))),
        "endsWith" => V::I(i32::from(s.ends_with(&*arg_str(vm, 1)?))),
        "contains" => V::I(i32::from(s.contains(&*arg_str(vm, 1)?))),
        "indexOf" if desc.starts_with("(Ljava/lang/String;") => {
            let t = arg_str(vm, 1)?;
            V::I(
                s.find(&*t)
                    .map_or(-1, |b| s[..b].encode_utf16().count() as i32),
            )
        }
        "concat" => {
            let t = arg_str(vm, 1)?;
            let text = format!("{s}{t}");
            vm.string(&text)
        }
        "substring" => {
            let units: Vec<u16> = s.encode_utf16().collect();
            let from = args[1].i()? as usize;
            let to = if args.len() > 2 {
                args[2].i()? as usize
            } else {
                units.len()
            };
            let text = String::from_utf16_lossy(
                units
                    .get(from..to)
                    .ok_or_else(|| fatal("substring bounds"))?,
            );
            vm.string(&text)
        }
        "replace" if desc == "(CC)Ljava/lang/String;" => {
            let (from, to) = (args[1].i()? as u32, args[2].i()? as u32);
            let (from, to) = (
                char::from_u32(from).unwrap_or('\0'),
                char::from_u32(to).unwrap_or('\0'),
            );
            let text = s.replace(from, &to.to_string());
            vm.string(&text)
        }
        "replace" if desc.starts_with("(Ljava/lang/CharSequence;") => {
            let (from, to) = (arg_str(vm, 1)?, arg_str(vm, 2)?);
            let text = s.replace(&*from, &to);
            vm.string(&text)
        }
        "replace" if desc == "(CC)Ljava/lang/String;" => {
            let (from, to) = (args[1].i()? as u32, args[2].i()? as u32);
            let (from, to) = (
                char::from_u32(from).unwrap_or('\0'),
                char::from_u32(to).unwrap_or('\0'),
            );
            let text: String = s.chars().map(|c| if c == from { to } else { c }).collect();
            vm.string(&text)
        }
        // A regular expression with no special characters is plain text.
        "replaceAll" | "replaceFirst"
            if !arg_str(vm, 1)?.contains([
                '\\', '[', ']', '(', ')', '{', '}', '.', '*', '+', '?', '^', '$', '|',
            ]) =>
        {
            let (from, to) = (arg_str(vm, 1)?, arg_str(vm, 2)?);
            let text = if name == "replaceAll" {
                s.replace(&*from, &to)
            } else {
                s.replacen(&*from, &to, 1)
            };
            vm.string(&text)
        }
        "replace" => {
            let (from, to) = (arg_str(vm, 1)?, arg_str(vm, 2)?);
            let text = s.replace(&*from, &to);
            vm.string(&text)
        }
        "toLowerCase" => {
            let text = s.to_lowercase();
            vm.string(&text)
        }
        "toUpperCase" => {
            let text = s.to_uppercase();
            vm.string(&text)
        }
        "compareTo" => {
            let t = arg_str(vm, 1)?;
            let (a, b): (Vec<u16>, Vec<u16>) =
                (s.encode_utf16().collect(), t.encode_utf16().collect());
            let common = a.iter().zip(&b).position(|(x, y)| x != y);
            V::I(match common {
                Some(i) => i32::from(a[i]) - i32::from(b[i]),
                None => a.len() as i32 - b.len() as i32,
            })
        }
        "formatted" => {
            let values = elements(vm, args[1])?;
            let text = java_format(vm, s, &values)?;
            vm.string(&text)
        }
        _ => return Err(fatal(format!("native String.{name}{desc}"))),
    })
}

fn nat_method(vm: &mut Vm, n: Nat, owner: &str, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let recv = args[0];
    let a = |i: usize| args[i];
    // An inert value answers everything with another inert value.
    if matches!(n, Nat::Inert) {
        return Ok(inert_result(vm, desc));
    }
    // Every collection.
    match name {
        "iterator" | "listIterator" => {
            let items = elements(vm, recv)?;
            return Ok(vm.alloc(Obj::Nat(Nat::Iter { items, at: 0 })));
        }
        "stream" if !matches!(n, Nat::Stream(_)) => {
            let items = elements(vm, recv)?;
            return Ok(vm.alloc(Obj::Nat(Nat::Stream(items))));
        }
        "forEach" if !matches!(n, Nat::HMap(_) | Nat::LMap(_) | Nat::EMap(_)) => {
            for item in elements(vm, recv)? {
                vm.call_function(a(1), "accept", &[item])?;
            }
            return Ok(V::N);
        }
        _ => {}
    }
    match n {
        Nat::List(items) => list_method(vm, items, name, desc, args),
        Nat::ListBuilder(items) => match name {
            "add" => {
                if let Obj::Nat(Nat::ListBuilder(v)) = vm.obj_mut(recv)? {
                    v.push(a(1));
                }
                Ok(recv)
            }
            "addAll" => {
                let more = elements(vm, a(1))?;
                if let Obj::Nat(Nat::ListBuilder(v)) = vm.obj_mut(recv)? {
                    v.extend(more);
                }
                Ok(recv)
            }
            "build" => Ok(new_list(vm, items)),
            _ => Err(fatal(format!("native ImmutableList.Builder.{name}"))),
        },
        Nat::HMap(_) | Nat::LMap(_) | Nat::EMap(_) => map_method(vm, n, name, desc, args),
        Nat::MapBuilder(_) => match name {
            "put" => {
                let (key, _) = key_of(vm, a(1))?;
                if let Obj::Nat(Nat::MapBuilder(v)) = vm.obj_mut(recv)? {
                    v.push((key, a(1), a(2)));
                }
                Ok(recv)
            }
            "putAll" => {
                let pairs = map_entries(vm, a(1))?;
                for (k, v) in pairs {
                    let (key, _) = key_of(vm, k)?;
                    if let Obj::Nat(Nat::MapBuilder(e)) = vm.obj_mut(recv)? {
                        e.push((key, k, v));
                    }
                }
                Ok(recv)
            }
            "build" | "buildOrThrow" | "buildKeepingLast" => {
                let Nat::MapBuilder(entries) = n else {
                    unreachable!()
                };
                let mut out: Vec<(Key, V, V)> = Vec::new();
                for (key, k, v) in entries {
                    if let Some(e) = out.iter_mut().find(|e| e.0 == key) {
                        if name == "buildKeepingLast" {
                            e.2 = v;
                            continue;
                        }
                        return Err(vm.throw(
                            "java/lang/IllegalArgumentException",
                            "Multiple entries with same key",
                        ));
                    }
                    out.push((key, k, v));
                }
                Ok(vm.alloc(Obj::Nat(Nat::LMap(out))))
            }
            _ => Err(fatal(format!("native ImmutableMap.Builder.{name}"))),
        },
        Nat::HSet(_) | Nat::LSet(_) | Nat::EnumSet { .. } => set_method(vm, n, name, desc, args),
        Nat::Iter { items, at } => match name {
            "hasNext" => Ok(V::I(i32::from(at < items.len()))),
            "next" => {
                if at >= items.len() {
                    return Err(vm.throw("java/util/NoSuchElementException", ""));
                }
                if let Obj::Nat(Nat::Iter { at: pos, .. }) = vm.obj_mut(recv)? {
                    *pos += 1;
                }
                Ok(items[at])
            }
            _ => Err(fatal(format!("native Iterator.{name}"))),
        },
        Nat::Entry(k, v) => match name {
            "getKey" => Ok(k),
            "getValue" => Ok(v),
            // fastutil's primitive entries.
            "getIntKey" | "getLongKey" | "getDoubleKey" | "getBooleanKey" => unbox(vm, k),
            "getIntValue" | "getLongValue" | "getDoubleValue" | "getFloatValue"
            | "getBooleanValue" => unbox(vm, v),
            "equals" => Ok(V::I(i32::from(match nat(vm, a(1))? {
                Some(Nat::Entry(k2, v2)) => equals(vm, k, k2)? && equals(vm, v, v2)?,
                _ => false,
            }))),
            _ => Err(fatal(format!("native Map.Entry.{name}"))),
        },
        Nat::Lambda(lambda) => {
            if matches!(name, "equals" | "hashCode" | "toString") && owner == "java/lang/Object" {
                return object_method(vm, name, desc, args);
            }
            // A default method of the functional interface (andThen, compose...) is in the jar's interface or the
            // library; the abstract one is the lambda itself.
            if !owner.starts_with("java/") {
                if let Some((class, i)) = vm.find_virtual(owner, name, desc)? {
                    let method = &class.methods[i] as *const crate::class::Method;
                    // SAFETY: as in Vm::invoke_static.
                    return vm.call(&class, unsafe { &*method }, args.to_vec());
                }
            }
            // java.util.function's combiners: a new function made of this one and the others.
            if owner.starts_with("java/util/function/") || owner == "java/util/Comparator" {
                let combined = match name {
                    "or" => Some(10),
                    "and" => Some(11),
                    "negate" => Some(12),
                    "andThen" if owner.ends_with("Consumer") => Some(15),
                    "andThen" => Some(13),
                    "compose" => Some(14),
                    "reversed" if owner == "java/util/Comparator" => Some(16),
                    "thenComparing"
                        if owner == "java/util/Comparator" && desc.contains("Comparator;)") =>
                    {
                        Some(17)
                    }
                    _ => None,
                };
                if let Some(kind) = combined {
                    return Ok(vm.alloc(Obj::Nat(Nat::Lambda(Lambda {
                        kind,
                        class: owner.into(),
                        name: name.into(),
                        desc: desc.into(),
                        captured: args.to_vec(),
                        erased: "(Ljava/lang/Object;)Ljava/lang/Object;".into(),
                    }))));
                }
            }
            if name == "andThen" {
                return Err(fatal("native Function.andThen"));
            }
            run_lambda(vm, &lambda, &args[1..])
        }
        Nat::Vec3(v) => vec3_method(vm, v, name, desc, args),
        Nat::Enum { class, ordinal } => enum_method(vm, &class, ordinal, name, desc, args),
        Nat::Ident(ns, path) => match name {
            "getPath" => Ok(vm.string(&path)),
            "getNamespace" => Ok(vm.string(&ns)),
            "toString" => {
                let text = format!("{ns}:{path}");
                Ok(vm.string(&text))
            }
            "withPath" if desc.starts_with("(Ljava/lang/String;)") => {
                let p = vm.str_of(a(1))?;
                Ok(vm.alloc(Obj::Nat(Nat::Ident(ns, p))))
            }
            "withPath" => {
                // withPath(UnaryOperator<String>)
                let old = vm.string(&path);
                let made = vm.call_function(a(1), "apply", &[old])?;
                let p = vm.str_of(made)?;
                Ok(vm.alloc(Obj::Nat(Nat::Ident(ns, p))))
            }
            "toLanguageKey" | "toShortLanguageKey" | "toDebugFileName" => {
                let text = match (name, args.len()) {
                    ("toLanguageKey", 1) => format!("{ns}.{path}"),
                    ("toLanguageKey", 2) => format!("{}.{ns}.{path}", vm.str_of(a(1))?),
                    ("toLanguageKey", _) => {
                        format!("{}.{ns}.{path}.{}", vm.str_of(a(1))?, vm.str_of(a(2))?)
                    }
                    ("toShortLanguageKey", _) if &*ns == "minecraft" => path.to_string(),
                    ("toShortLanguageKey", _) => format!("{ns}.{path}"),
                    _ => format!("{ns}/{path}"),
                };
                Ok(vm.string(&text))
            }
            "compareTo" => match nat(vm, a(1))? {
                Some(Nat::Ident(ns2, path2)) => {
                    // Identifier.compareTo: by path, then by namespace, as String.compareTo.
                    let cmp = |x: &str, y: &str| -> i32 {
                        let (x, y): (Vec<u16>, Vec<u16>) =
                            (x.encode_utf16().collect(), y.encode_utf16().collect());
                        x.iter()
                            .zip(&y)
                            .find(|(p, q)| p != q)
                            .map_or(x.len() as i32 - y.len() as i32, |(p, q)| {
                                i32::from(*p) - i32::from(*q)
                            })
                    };
                    let by_path = cmp(&path, &path2);
                    Ok(V::I(if by_path != 0 {
                        by_path
                    } else {
                        cmp(&ns, &ns2)
                    }))
                }
                _ => Err(fatal("Identifier.compareTo with something else")),
            },
            "withSuffix" => {
                let s = vm.str_of(a(1))?;
                let p = format!("{path}{s}");
                Ok(vm.alloc(Obj::Nat(Nat::Ident(ns, p.into()))))
            }
            "withPrefix" => {
                let s = vm.str_of(a(1))?;
                let p = format!("{s}{path}");
                Ok(vm.alloc(Obj::Nat(Nat::Ident(ns, p.into()))))
            }
            "equals" => Ok(V::I(i32::from(equals(vm, recv, a(1))?))),
            "hashCode" => Ok(V::I(
                java_hash(&ns)
                    .wrapping_mul(31)
                    .wrapping_add(java_hash(&path)),
            )),
            _ => Err(fatal(format!("native Identifier.{name}{desc}"))),
        },
        Nat::Sb(text) => match name {
            "append" => {
                let kind = arg_kinds(desc).first().copied().unwrap_or(b'L');
                let more = to_text(vm, a(1), kind)?;
                if let Obj::Nat(Nat::Sb(t)) = vm.obj_mut(recv)? {
                    t.push_str(&more);
                }
                Ok(recv)
            }
            "toString" => Ok(vm.string(&text)),
            "length" => Ok(V::I(text.encode_utf16().count() as i32)),
            _ => Err(fatal(format!("native StringBuilder.{name}"))),
        },
        Nat::Stream(items) => stream_method(vm, items, name, desc, args),
        Nat::Opt(o) => match name {
            "isPresent" => Ok(V::I(i32::from(o.is_some()))),
            "isEmpty" => Ok(V::I(i32::from(o.is_none()))),
            "get" | "orElseThrow" => {
                o.ok_or_else(|| vm.throw("java/util/NoSuchElementException", "No value present"))
            }
            "orElse" => Ok(o.unwrap_or(a(1))),
            "orElseThrow" if args.len() == 2 => match o {
                Some(v) => Ok(v),
                None => {
                    let e = vm.call_function(a(1), "get", &[])?;
                    Err(Thrown::Java(e))
                }
            },
            "orElseGet" => match o {
                Some(v) => Ok(v),
                None => vm.call_function(a(1), "get", &[]),
            },
            "map" => {
                let mapped = match o {
                    Some(v) => {
                        let m = vm.call_function(a(1), "apply", &[v])?;
                        (m != V::N).then_some(m)
                    }
                    None => None,
                };
                Ok(vm.alloc(Obj::Nat(Nat::Opt(mapped))))
            }
            "flatMap" => match o {
                Some(v) => vm.call_function(a(1), "apply", &[v]),
                None => Ok(vm.alloc(Obj::Nat(Nat::Opt(None)))),
            },
            "filter" => {
                let kept = match o {
                    Some(v) if vm.call_function(a(1), "test", &[v])?.i()? != 0 => Some(v),
                    _ => None,
                };
                Ok(vm.alloc(Obj::Nat(Nat::Opt(kept))))
            }
            "ifPresent" => {
                if let Some(v) = o {
                    vm.call_function(a(1), "accept", &[v])?;
                }
                Ok(V::N)
            }
            "ifPresentOrElse" => {
                match o {
                    Some(v) => vm.call_function(a(1), "accept", &[v])?,
                    None => vm.call_function(a(2), "run", &[])?,
                };
                Ok(V::N)
            }
            "or" => match o {
                Some(_) => Ok(recv),
                None => vm.call_function(a(1), "get", &[]),
            },
            "stream" => {
                let items: Vec<V> = o.into_iter().collect();
                Ok(vm.alloc(Obj::Nat(Nat::Stream(items))))
            }
            "equals" => Ok(V::I(i32::from(match nat(vm, a(1))? {
                Some(Nat::Opt(p)) => match (o, p) {
                    (None, None) => true,
                    (Some(x), Some(y)) => equals(vm, x, y)?,
                    _ => false,
                },
                _ => false,
            }))),
            "hashCode" => Ok(match o {
                Some(v) => vm.invoke_virtual("java/lang/Object", "hashCode", "()I", vec![v])?,
                None => V::I(0),
            }),
            _ => Err(fatal(format!("native Optional.{name}"))),
        },
        Nat::Boxed(inner) => match name {
            "intValue" | "floatValue" | "doubleValue" | "booleanValue" | "longValue" => {
                Ok(match (name, inner) {
                    ("intValue", V::F(f)) => V::I(f as i32),
                    ("floatValue", V::I(i)) => V::F(i as f32),
                    ("doubleValue", V::F(f)) => V::D(f64::from(f)),
                    ("doubleValue", V::I(i)) => V::D(f64::from(i)),
                    (_, v) => v,
                })
            }
            "equals" => Ok(V::I(i32::from(equals(vm, recv, a(1))?))),
            "hashCode" => Ok(match inner {
                V::F(f) => V::I(f.to_bits() as i32),
                V::I(i) => V::I(i),
                _ => V::I(0),
            }),
            "toString" => {
                let kind = match inner {
                    V::F(_) => b'F',
                    V::D(_) => b'D',
                    _ => b'I',
                };
                let text = to_text(vm, inner, kind)?;
                Ok(vm.string(&text))
            }
            "compareTo" => {
                let other = unbox(vm, a(1))?;
                Ok(V::I(match (inner, other) {
                    (V::I(x), V::I(y)) => x.cmp(&y) as i32,
                    (V::F(x), V::F(y)) => x.total_cmp(&y) as i32,
                    _ => 0,
                }))
            }
            _ => Err(fatal(format!("native box {name}"))),
        },
        Nat::ClassRef(c) => match name {
            "getSimpleName" => {
                let simple = c.rsplit(['/', '$']).next().unwrap_or(&c).to_owned();
                Ok(vm.string(&simple))
            }
            "getName" => {
                let text = c.replace('/', ".");
                Ok(vm.string(&text))
            }
            "desiredAssertionStatus" => Ok(V::I(0)),
            // No resource files are opened: callers fall back to their built-in values.
            "getResourceAsStream" | "getResource" => Ok(V::N),
            "cast" => Ok(a(1)),
            // Reflection on members is not done: callers take their fallback.
            "getDeclaredMethod"
            | "getMethod"
            | "getDeclaredField"
            | "getField"
            | "getDeclaredConstructor"
            | "getConstructor" => {
                Err(vm.throw("java/lang/NoSuchMethodException", &format!("{c}.{name}")))
            }
            "isPrimitive" => Ok(V::I(i32::from(!c.contains('/')))),
            "isArray" => Ok(V::I(i32::from(c.starts_with('[')))),
            "isInterface" => {
                let c = c.to_string();
                // A class with no superclass other than Object and no fields of its own is taken for an interface
                // only when it is abstract all through: the parser keeps no access flags for classes.
                Ok(V::I(i32::from(vm.class(&c)?.is_some_and(|k| {
                    k.super_name.as_deref() == Some("java/lang/Object")
                        && k.methods.iter().all(|m| {
                            m.access & 0x0400 != 0
                                || m.access & 0x0008 != 0
                                || &*m.name == "<clinit>"
                        })
                }))))
            }
            "getSuperclass" => {
                let c = c.to_string();
                Ok(match vm.class(&c)?.and_then(|k| k.super_name.clone()) {
                    Some(s) => vm.alloc(Obj::Nat(Nat::ClassRef(s))),
                    None => V::N,
                })
            }
            "isAssignableFrom" => {
                let other = match nat(vm, a(1))? {
                    Some(Nat::ClassRef(o)) => o,
                    _ => return Ok(V::I(0)),
                };
                let c = c.to_string();
                Ok(V::I(i32::from(vm.is_a(&other, &c)?)))
            }
            "hashCode" => Ok(V::I(java_hash(&c))),
            "equals" => Ok(V::I(i32::from(
                matches!(nat(vm, a(1))?, Some(Nat::ClassRef(o)) if o == c),
            ))),
            "toString" => {
                let text = format!("class {}", c.replace('/', "."));
                Ok(vm.string(&text))
            }
            "isInstance" => {
                let c = c.to_string();
                Ok(V::I(i32::from(a(1) != V::N && vm.instance_of(a(1), &c)?)))
            }
            // An enum's constants: its values(), native for the enums done here.
            "getEnumConstants" => {
                let c = c.to_string();
                vm.invoke_static(&c, "values", &format!("()[L{c};"), Vec::new())
            }
            "isEnum" => Ok(V::I(i32::from(
                c.as_ref() == AXIS
                    || c.as_ref() == DIRECTION
                    || vm.get_static(&c, "$VALUES").is_ok(),
            ))),
            _ => Err(fatal(format!("native Class.{name}"))),
        },
        Nat::Collector(_) | Nat::Object => object_method(vm, name, desc, args),
        Nat::Bits(words) => bitset_method(vm, recv, words, name, desc, args),
        Nat::Regex(p) => match name {
            "matcher" => {
                let t = vm.str_of(a(1))?;
                Ok(vm.alloc(Obj::Nat(Nat::Matcher(p, t))))
            }
            "pattern" | "toString" => Ok(vm.string(&p)),
            _ => Err(fatal(format!("native Pattern.{name}{desc}"))),
        },
        Nat::Matcher(p, t) => match name {
            "matches" => Ok(V::I(i32::from(regex_full(&p, &t)?))),
            "find" | "lookingAt" => Ok(V::I(i32::from(regex_find(&p, &t)?))),
            _ => Err(fatal(format!("native Matcher.{name}{desc}"))),
        },
        Nat::Memo(supplier, value) => match name {
            "get" => match value {
                Some(v) => Ok(v),
                None => {
                    let v = vm.call_function(supplier, "get", &[])?;
                    if let Obj::Nat(Nat::Memo(_, slot)) = vm.obj_mut(recv)? {
                        *slot = Some(v);
                    }
                    Ok(v)
                }
            },
            _ => Ok(inert_result(vm, desc)),
        },
        Nat::Scoped(bindings) => match name {
            "where" => {
                let mut more = bindings.clone();
                more.push((a(1), a(2)));
                Ok(vm.alloc(Obj::Nat(Nat::Scoped(more))))
            }
            "run" | "call" => {
                let mut saved = Vec::new();
                for &(key, value) in &bindings {
                    if let Obj::Nat(Nat::Local(slot)) = vm.obj_mut(key)? {
                        saved.push((key, std::mem::replace(slot, value)));
                    }
                }
                let method = if name == "run" { "run" } else { "call" };
                let result = vm.call_function(a(1), method, &[]);
                for (key, old) in saved.into_iter().rev() {
                    if let Obj::Nat(Nat::Local(slot)) = vm.obj_mut(key)? {
                        *slot = old;
                    }
                }
                let v = result?;
                Ok(if name == "run" { V::N } else { v })
            }
            "get" => {
                let found = bindings
                    .iter()
                    .rev()
                    .find(|(k, _)| *k == a(1))
                    .map(|&(_, v)| v);
                found.ok_or_else(|| vm.throw("java/util/NoSuchElementException", "not bound"))
            }
            _ => Ok(inert_result(vm, desc)),
        },
        Nat::Local(value) => match name {
            "isBound" => Ok(V::I(i32::from(value != V::N))),
            "orElse" => Ok(if value == V::N { a(1) } else { value }),
            "get" if value == V::N && owner.contains("ScopedValue") => {
                Err(vm.throw("java/util/NoSuchElementException", "ScopedValue not bound"))
            }
            "get" => Ok(value),
            "set" => {
                if let Obj::Nat(Nat::Local(v)) = vm.obj_mut(recv)? {
                    *v = a(1);
                }
                Ok(V::N)
            }
            _ => Ok(inert_result(vm, desc)),
        },
        Nat::Cache(loader) => match name {
            "getUnchecked" | "apply" | "getIfPresent" | "get" | "getAll" if args.len() >= 2 => {
                if args.len() == 3 {
                    // get(key, callable)
                    vm.call_function(a(2), "call", &[])
                } else if loader == V::N {
                    Ok(V::N)
                } else {
                    vm.call_function(loader, "load", &[a(1)])
                }
            }
            _ => Ok(inert_result(vm, desc)),
        },
        Nat::Fluent(class) => {
            if name == "intern" && class.ends_with("Interner") {
                Ok(a(1))
            } else if name == "build" && class.contains("CacheBuilder") {
                let loader = args.get(1).copied().unwrap_or(V::N);
                Ok(vm.alloc(Obj::Nat(Nat::Cache(loader))))
            } else if name == "makeMap" {
                Ok(vm.alloc(Obj::Nat(Nat::HMap(JMap::new()))))
            } else if desc.ends_with(&format!("L{class};")) {
                Ok(recv)
            } else {
                Ok(inert_result(vm, desc))
            }
        }
        Nat::Inert => Ok(inert_result(vm, desc)),
    }
}

fn list_method(vm: &mut Vm, items: Vec<V>, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let recv = args[0];
    let a = |i: usize| args[i];
    macro_rules! with {
        ($v:ident, $body:expr) => {{
            if let Obj::Nat(Nat::List($v)) = vm.obj_mut(recv)? {
                $body
            } else {
                unreachable!()
            }
        }};
    }
    Ok(match name {
        "size" => V::I(items.len() as i32),
        "isEmpty" => V::I(i32::from(items.is_empty())),
        "add" if desc == "(Ljava/lang/Object;)Z" => {
            with!(v, v.push(a(1)));
            V::I(1)
        }
        "add" => {
            let i = a(1).i()? as usize;
            with!(v, v.insert(i.min(v.len()), a(2)));
            V::N
        }
        "addAll" => {
            let more = elements(vm, args[args.len() - 1])?;
            with!(v, v.extend(more));
            V::I(1)
        }
        "get" => {
            let i = a(1).i()?;
            match items.get(i as usize) {
                Some(&v) if i >= 0 => v,
                _ => return Err(vm.throw("java/lang/IndexOutOfBoundsException", &i.to_string())),
            }
        }
        "set" => {
            let i = a(1).i()? as usize;
            let old = items
                .get(i)
                .copied()
                .ok_or_else(|| fatal("List.set bounds"))?;
            with!(v, v[i] = a(2));
            old
        }
        "getFirst" => *items
            .first()
            .ok_or_else(|| fatal("getFirst of an empty list"))?,
        "getLast" => *items
            .last()
            .ok_or_else(|| fatal("getLast of an empty list"))?,
        "contains" => {
            let mut found = false;
            for &x in &items {
                if equals(vm, x, a(1))? {
                    found = true;
                    break;
                }
            }
            V::I(i32::from(found))
        }
        "indexOf" => {
            let mut at = -1;
            for (i, &x) in items.iter().enumerate() {
                if equals(vm, x, a(1))? {
                    at = i as i32;
                    break;
                }
            }
            V::I(at)
        }
        "remove" if desc == "(I)Ljava/lang/Object;" => {
            let i = a(1).i()? as usize;
            let old = items
                .get(i)
                .copied()
                .ok_or_else(|| fatal("List.remove bounds"))?;
            with!(v, v.remove(i));
            old
        }
        "clear" => {
            with!(v, v.clear());
            V::N
        }
        "toArray" => vm.alloc(Obj::Arr(items)),
        "subList" => {
            let (from, to) = (a(1).i()? as usize, a(2).i()? as usize);
            new_list(vm, items[from..to].to_vec())
        }
        "reversed" => new_list(vm, items.into_iter().rev().collect()),
        "equals" => V::I(i32::from(recv == a(1))),
        "hashCode" => V::I(match recv {
            V::R(r) => r as i32,
            _ => 0,
        }),
        _ => return Err(fatal(format!("native List.{name}{desc}"))),
    })
}

fn map_method(vm: &mut Vm, n: Nat, name: &str, desc: &str, args: &[V]) -> Res<V> {
    // fastutil's typed names for the same views and calls.
    let name = match name {
        "object2IntEntrySet"
        | "reference2IntEntrySet"
        | "int2ObjectEntrySet"
        | "object2ObjectEntrySet"
        | "reference2ObjectEntrySet"
        | "object2BooleanEntrySet"
        | "object2FloatEntrySet"
        | "object2DoubleEntrySet"
        | "object2LongEntrySet"
        | "int2IntEntrySet" => "entrySet",
        "removeInt" | "removeLong" => "remove",
        "containsInt" => "containsKey",
        "putIfAbsentInt" => "putIfAbsent",
        other => other,
    };
    let recv = args[0];
    let a = |i: usize| args[i];
    let lookup = |vm: &Vm, n: &Nat, k: V| -> Res<Option<V>> {
        let (key, hash) = key_of(vm, k)?;
        Ok(match n {
            Nat::HMap(map) => map.get(&key, hash),
            Nat::LMap(entries) | Nat::EMap(entries) => {
                entries.iter().find(|e| e.0 == key).map(|e| e.2)
            }
            _ => None,
        })
    };
    let put = |vm: &mut Vm, k: V, v: V| -> Res<Option<V>> {
        let (key, hash) = key_of(vm, k)?;
        Ok(match vm.obj_mut(recv)? {
            Obj::Nat(Nat::HMap(map)) => map.put(key, hash, k, v),
            Obj::Nat(Nat::LMap(entries)) => lmap_put(entries, key, k, v),
            Obj::Nat(Nat::EMap(entries)) => emap_put(entries, key, k, v),
            _ => None,
        })
    };
    Ok(match name {
        "size" => V::I(match &n {
            Nat::HMap(m) => m.len() as i32,
            Nat::LMap(e) | Nat::EMap(e) => e.len() as i32,
            _ => 0,
        }),
        "isEmpty" => V::I(i32::from(map_entries(vm, recv)?.is_empty())),
        "get" => lookup(vm, &n, a(1))?.unwrap_or(V::N),
        // fastutil's primitive gets: the default return value (0 unless set) for a missing key.
        "getInt" | "getLong" | "getBoolean" => match lookup(vm, &n, a(1))? {
            Some(v) => unbox(vm, v)?,
            None => match &n {
                Nat::HMap(m) => m.dflt.unwrap_or(V::I(0)),
                _ => V::I(0),
            },
        },
        "defaultReturnValue" => {
            if args.len() > 1 {
                if let Obj::Nat(Nat::HMap(m)) = vm.obj_mut(recv)? {
                    m.dflt = Some(a(1));
                }
                V::N
            } else {
                match &n {
                    Nat::HMap(m) => m.dflt.unwrap_or(V::I(0)),
                    _ => V::I(0),
                }
            }
        }
        "getOrDefault" => lookup(vm, &n, a(1))?.unwrap_or(a(2)),
        "containsKey" => V::I(i32::from(lookup(vm, &n, a(1))?.is_some())),
        "put" => put(vm, a(1), a(2))?.unwrap_or(V::N),
        // BiMap.inverse: values to keys, in the same order.
        // fastutil's addTo: adds to the value (0 or the default when missing), answering the old one.
        "addTo" => {
            let old = match lookup(vm, &n, a(1))? {
                Some(v) => unbox(vm, v)?,
                None => match &n {
                    Nat::HMap(m) => m.dflt.unwrap_or(V::I(0)),
                    _ => V::I(0),
                },
            };
            let sum = match (old, a(2)) {
                (V::I(x), V::I(y)) => V::I(x.wrapping_add(y)),
                (V::J(x), V::J(y)) => V::J(x.wrapping_add(y)),
                (V::F(x), V::F(y)) => V::F(x + y),
                (V::D(x), V::D(y)) => V::D(x + y),
                (_, y) => y,
            };
            put(vm, a(1), sum)?;
            old
        }
        "containsValue" => {
            let mut found = false;
            for (_, v) in map_entries(vm, recv)? {
                if equals(vm, v, a(1))? {
                    found = true;
                    break;
                }
            }
            V::I(i32::from(found))
        }
        "inverse" => {
            let pairs: Vec<(V, V)> = map_entries(vm, recv)?
                .into_iter()
                .map(|(k, v)| (v, k))
                .collect();
            new_lmap(vm, pairs)?
        }
        "putIfAbsent" => match lookup(vm, &n, a(1))? {
            Some(v) if v != V::N => v,
            _ => {
                put(vm, a(1), a(2))?;
                V::N
            }
        },
        "putAll" => {
            let pairs = map_entries(vm, a(1))?;
            if matches!(n, Nat::HMap(_)) {
                // HashMap.putAll sizes the table for the incoming entries first (putMapEntries).
                let entries = keyed(vm, pairs)?;
                if let Obj::Nat(Nat::HMap(map)) = vm.obj_mut(recv)? {
                    map.put_all(entries);
                }
            } else {
                for (k, v) in pairs {
                    put(vm, k, v)?;
                }
            }
            V::N
        }
        "remove" => {
            let (key, hash) = key_of(vm, a(1))?;
            match vm.obj_mut(recv)? {
                Obj::Nat(Nat::HMap(map)) => map.remove(&key, hash).unwrap_or(V::N),
                Obj::Nat(Nat::LMap(entries) | Nat::EMap(entries)) => {
                    match entries.iter().position(|e| e.0 == key) {
                        Some(i) => entries.remove(i).2,
                        None => V::N,
                    }
                }
                _ => V::N,
            }
        }
        "computeIfAbsent" => match lookup(vm, &n, a(1))? {
            Some(v) if v != V::N => v,
            _ => {
                let made = vm.call_function(a(2), "apply", &[a(1)])?;
                if made != V::N {
                    put(vm, a(1), made)?;
                }
                made
            }
        },
        "entrySet" => {
            let entries = map_entries(vm, recv)?;
            let items: Vec<V> = entries
                .into_iter()
                .map(|(k, v)| vm.alloc(Obj::Nat(Nat::Entry(k, v))))
                .collect();
            vm.alloc(Obj::Nat(Nat::List(items)))
        }
        "keySet" => {
            let keys = map_entries(vm, recv)?.into_iter().map(|(k, _)| k).collect();
            new_lset(vm, keys)?
        }
        "values" => {
            let values = map_entries(vm, recv)?.into_iter().map(|(_, v)| v).collect();
            new_list(vm, values)
        }
        "forEach" => {
            for (k, v) in map_entries(vm, recv)? {
                vm.call_function(a(1), "accept", &[k, v])?;
            }
            V::N
        }
        "clear" => {
            match vm.obj_mut(recv)? {
                Obj::Nat(Nat::HMap(map)) => *map = JMap::new(),
                Obj::Nat(Nat::LMap(entries) | Nat::EMap(entries)) => entries.clear(),
                _ => {}
            }
            V::N
        }
        _ => return Err(fatal(format!("native Map.{name}{desc}"))),
    })
}

fn set_method(vm: &mut Vm, n: Nat, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let recv = args[0];
    let a = |i: usize| args[i];
    let contains = |vm: &Vm, n: &Nat, v: V| -> Res<bool> {
        let (key, hash) = key_of(vm, v)?;
        Ok(match n {
            Nat::HSet(map) => map.get(&key, hash).is_some(),
            Nat::LSet(items) => items.iter().any(|e| e.0 == key),
            Nat::EnumSet { bits, .. } => match key {
                Key::Enum(_, o) => bits & (1 << o) != 0,
                _ => false,
            },
            _ => false,
        })
    };
    Ok(match name {
        "contains" => V::I(i32::from(contains(vm, &n, a(1))?)),
        "size" => V::I(elements(vm, recv)?.len() as i32),
        "isEmpty" => V::I(i32::from(elements(vm, recv)?.is_empty())),
        "add" => {
            let was = contains(vm, &n, a(1))?;
            let (key, hash) = key_of(vm, a(1))?;
            match vm.obj_mut(recv)? {
                Obj::Nat(Nat::HSet(map)) => {
                    map.put(key, hash, a(1), V::N);
                }
                Obj::Nat(Nat::LSet(items)) => {
                    if !was {
                        items.push((key, a(1)));
                    }
                }
                Obj::Nat(Nat::EnumSet { bits, .. }) => {
                    if let Key::Enum(_, o) = key {
                        *bits |= 1 << o;
                    }
                }
                _ => {}
            }
            V::I(i32::from(!was))
        }
        "addAll" => {
            for item in elements(vm, a(1))? {
                set_method(vm, n.clone(), "add", desc, &[recv, item])?;
            }
            V::I(1)
        }
        "remove" => {
            let (key, hash) = key_of(vm, a(1))?;
            let removed = match vm.obj_mut(recv)? {
                Obj::Nat(Nat::HSet(map)) => map.remove(&key, hash).is_some(),
                Obj::Nat(Nat::LSet(items)) => match items.iter().position(|e| e.0 == key) {
                    Some(i) => {
                        items.remove(i);
                        true
                    }
                    None => false,
                },
                Obj::Nat(Nat::EnumSet { bits, .. }) => match key {
                    Key::Enum(_, o) if *bits & (1 << o) != 0 => {
                        *bits &= !(1 << o);
                        true
                    }
                    _ => false,
                },
                _ => false,
            };
            V::I(i32::from(removed))
        }
        "toArray" => {
            let items = elements(vm, recv)?;
            vm.alloc(Obj::Arr(items))
        }
        _ => return Err(fatal(format!("native Set.{name}{desc}"))),
    })
}

fn stream_method(vm: &mut Vm, items: Vec<V>, name: &str, desc: &str, args: &[V]) -> Res<V> {
    let a = |i: usize| args[i];
    let stream = |vm: &mut Vm, items: Vec<V>| vm.alloc(Obj::Nat(Nat::Stream(items)));
    Ok(match name {
        "map" | "mapToObj" | "mapToInt" | "mapToDouble" | "mapToLong" => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(vm.call_function(a(1), "apply", &[item])?);
            }
            stream(vm, out)
        }
        "filter" => {
            let mut out = Vec::new();
            for item in items {
                if vm.call_function(a(1), "test", &[item])?.i()? != 0 {
                    out.push(item);
                }
            }
            stream(vm, out)
        }
        "flatMap" => {
            let mut out = Vec::new();
            for item in items {
                let inner = vm.call_function(a(1), "apply", &[item])?;
                out.extend(elements(vm, inner)?);
            }
            stream(vm, out)
        }
        "forEach" | "forEachOrdered" => {
            for item in items {
                vm.call_function(a(1), "accept", &[item])?;
            }
            V::N
        }
        "toList" => new_list(vm, items),
        "toArray" => vm.alloc(Obj::Arr(items)),
        "count" => V::J(items.len() as i64),
        "findFirst" | "findAny" => vm.alloc(Obj::Nat(Nat::Opt(items.first().copied()))),
        "limit" => {
            let n = a(1).j()?.max(0) as usize;
            stream(vm, items.into_iter().take(n).collect())
        }
        "skip" => {
            let n = a(1).j()?.max(0) as usize;
            stream(vm, items.into_iter().skip(n).collect())
        }
        "peek" => {
            for &item in &items {
                vm.call_function(a(1), "accept", &[item])?;
            }
            stream(vm, items)
        }
        "parallel" | "unordered" | "onClose" => stream(vm, items),
        "iterator" => vm.alloc(Obj::Nat(Nat::Iter { items, at: 0 })),
        "sum" => {
            // IntStream, LongStream or DoubleStream: the kind the descriptor answers.
            match return_kind(desc) {
                b'J' => {
                    let mut t: i64 = 0;
                    for v in items {
                        t = t.wrapping_add(unbox(vm, v)?.j()?);
                    }
                    V::J(t)
                }
                b'D' => {
                    let mut t = 0.0;
                    for v in items {
                        t += unbox(vm, v)?.d()?;
                    }
                    V::D(t)
                }
                _ => {
                    let mut t: i32 = 0;
                    for v in items {
                        t = t.wrapping_add(unbox(vm, v)?.i()?);
                    }
                    V::I(t)
                }
            }
        }
        "reduce" if args.len() == 3 => {
            let mut acc = a(1);
            for item in items {
                acc = vm.call_function(a(2), "apply", &[acc, item])?;
            }
            acc
        }
        "reduce" if args.len() == 2 => {
            let mut it = items.into_iter();
            let mut acc = it.next();
            if let Some(mut x) = acc {
                for item in it {
                    x = vm.call_function(a(1), "apply", &[x, item])?;
                }
                acc = Some(x);
            }
            vm.alloc(Obj::Nat(Nat::Opt(acc)))
        }
        "min" | "max" if args.len() == 2 => {
            let mut best: Option<V> = None;
            for item in items {
                best = Some(match best {
                    None => item,
                    Some(b) => {
                        let c = vm.call_function(a(1), "compare", &[item, b])?.i()?;
                        if (name == "min" && c < 0) || (name == "max" && c > 0) {
                            item
                        } else {
                            b
                        }
                    }
                });
            }
            vm.alloc(Obj::Nat(Nat::Opt(best)))
        }
        "sorted" => {
            let mut items = items;
            // Stable insertion sort, by the comparator or the natural order.
            for i in 1..items.len() {
                let mut j = i;
                while j > 0 {
                    let c = if args.len() == 2 {
                        vm.call_function(a(1), "compare", &[items[j - 1], items[j]])?
                            .i()?
                    } else {
                        java_compare(vm, items[j - 1], items[j])?
                    };
                    if c <= 0 {
                        break;
                    }
                    items.swap(j - 1, j);
                    j -= 1;
                }
            }
            stream(vm, items)
        }
        "anyMatch" | "allMatch" | "noneMatch" => {
            let mut any = false;
            let mut all = true;
            for item in items {
                let yes = vm.call_function(a(1), "test", &[item])?.i()? != 0;
                any |= yes;
                all &= yes;
            }
            V::I(i32::from(match name {
                "anyMatch" => any,
                "allMatch" => all,
                _ => !any,
            }))
        }
        "boxed" | "sequential" | "distinct" if name != "distinct" => stream(vm, items),
        "collect" if args.len() == 4 => {
            // collect(supplier, accumulator, combiner): one container, every item accumulated in order.
            let container = vm.call_function(a(1), "get", &[])?;
            for item in items {
                vm.call_function(a(2), "accept", &[container, item])?;
            }
            container
        }
        "collect" => {
            let collector = match nat(vm, a(1))? {
                Some(Nat::Collector(c)) => c,
                _ => return Err(fatal("Stream.collect with an unknown collector")),
            };
            match collector {
                Collector::ToList => new_list(vm, items),
                Collector::ToSet => new_hset(vm, items, SetSize::Default)?,
                Collector::Joining(sep) => {
                    let mut parts = Vec::new();
                    for item in items {
                        parts.push(to_text(vm, item, b'L')?);
                    }
                    let text = parts.join(&sep);
                    vm.string(&text)
                }
                Collector::ToMap(key_fn, value_fn, merge, supplier) => {
                    let map = if supplier == V::N {
                        new_hmap(vm, Vec::new())?
                    } else {
                        vm.call_function(supplier, "get", &[])?
                    };
                    for item in items {
                        let k = vm.call_function(key_fn, "apply", &[item])?;
                        let v = vm.call_function(value_fn, "apply", &[item])?;
                        let existing = vm.invoke_virtual(
                            "java/util/Map",
                            "get",
                            "(Ljava/lang/Object;)Ljava/lang/Object;",
                            vec![map, k],
                        )?;
                        let value = if existing != V::N {
                            if merge == V::N {
                                return Err(
                                    vm.throw("java/lang/IllegalStateException", "Duplicate key")
                                );
                            }
                            vm.call_function(merge, "apply", &[existing, v])?
                        } else {
                            v
                        };
                        vm.invoke_virtual(
                            "java/util/Map",
                            "put",
                            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                            vec![map, k, value],
                        )?;
                    }
                    map
                }
            }
        }
        _ => return Err(fatal(format!("native Stream.{name}{desc}"))),
    })
}

fn vec3_method(vm: &mut Vm, v: [f32; 3], name: &str, desc: &str, args: &[V]) -> Res<V> {
    let recv = args[0];
    let set = |vm: &mut Vm, x: [f32; 3]| -> Res<V> {
        if let Obj::Nat(Nat::Vec3(v)) = vm.obj_mut(recv)? {
            *v = x;
        }
        Ok(recv)
    };
    let other = |vm: &Vm, i: usize| -> Res<[f32; 3]> { vec3(vm, args[i]) };
    match (name, desc) {
        ("x", _) => Ok(V::F(v[0])),
        ("y", _) => Ok(V::F(v[1])),
        ("z", _) => Ok(V::F(v[2])),
        ("mul", "(F)Lorg/joml/Vector3f;") => {
            let s = args[1].f()?;
            set(vm, [v[0] * s, v[1] * s, v[2] * s])
        }
        ("mul", "(FFF)Lorg/joml/Vector3f;") => {
            let (x, y, z) = (args[1].f()?, args[2].f()?, args[3].f()?);
            set(vm, [v[0] * x, v[1] * y, v[2] * z])
        }
        ("mul", "(Lorg/joml/Vector3fc;)Lorg/joml/Vector3f;") => {
            let o = other(vm, 1)?;
            set(vm, [v[0] * o[0], v[1] * o[1], v[2] * o[2]])
        }
        ("add", "(FFF)Lorg/joml/Vector3f;") => {
            let (x, y, z) = (args[1].f()?, args[2].f()?, args[3].f()?);
            set(vm, [v[0] + x, v[1] + y, v[2] + z])
        }
        ("add", "(Lorg/joml/Vector3fc;)Lorg/joml/Vector3f;") => {
            let o = other(vm, 1)?;
            set(vm, [v[0] + o[0], v[1] + o[1], v[2] + o[2]])
        }
        ("sub", "(FFF)Lorg/joml/Vector3f;") => {
            let (x, y, z) = (args[1].f()?, args[2].f()?, args[3].f()?);
            set(vm, [v[0] - x, v[1] - y, v[2] - z])
        }
        ("sub", "(Lorg/joml/Vector3fc;)Lorg/joml/Vector3f;") => {
            let o = other(vm, 1)?;
            set(vm, [v[0] - o[0], v[1] - o[1], v[2] - o[2]])
        }
        ("negate", "()Lorg/joml/Vector3f;") => set(vm, [-v[0], -v[1], -v[2]]),
        ("set", "(FFF)Lorg/joml/Vector3f;") => {
            let (x, y, z) = (args[1].f()?, args[2].f()?, args[3].f()?);
            set(vm, [x, y, z])
        }
        ("set", "(Lorg/joml/Vector3fc;)Lorg/joml/Vector3f;") => {
            let o = other(vm, 1)?;
            set(vm, o)
        }
        ("div", "(F)Lorg/joml/Vector3f;") => {
            // JOML divides by multiplying with the reciprocal.
            let inv = 1.0 / args[1].f()?;
            set(vm, [v[0] * inv, v[1] * inv, v[2] * inv])
        }
        ("equals", _) => Ok(V::I(i32::from(vec3(vm, args[1]).ok() == Some(v)))),
        _ => Err(fatal(format!("native Vector3f.{name}{desc}"))),
    }
}

fn enum_method(
    vm: &mut Vm,
    class: &str,
    ordinal: i32,
    name: &str,
    desc: &str,
    args: &[V],
) -> Res<V> {
    let names: Vec<&str> = if class == AXIS {
        AXES.to_vec()
    } else {
        DIRECTIONS.iter().map(|d| d.0).collect()
    };
    let o = ordinal as usize;
    Ok(match name {
        "ordinal" | "get3DDataValue" => V::I(ordinal),
        "name" | "toString" => {
            let text = names[o].to_owned();
            vm.string(&text)
        }
        "getSerializedName" | "getName" => {
            let text = names[o].to_lowercase();
            vm.string(&text)
        }
        "equals" => V::I(i32::from(equals(vm, args[0], args[1])?)),
        "hashCode" => V::I(ordinal),
        "compareTo" => match nat(vm, args[1])? {
            Some(Nat::Enum { ordinal: other, .. }) => V::I(ordinal - other),
            _ => V::I(0),
        },
        "getStepX" if class == DIRECTION => V::I(DIRECTIONS[o].1),
        "getStepY" if class == DIRECTION => V::I(DIRECTIONS[o].2),
        "getStepZ" if class == DIRECTION => V::I(DIRECTIONS[o].3),
        "getUnitVec3f" if class == DIRECTION => {
            let (_, x, y, z) = DIRECTIONS[o];
            vm.alloc(Obj::Nat(Nat::Vec3([x as f32, y as f32, z as f32])))
        }
        "getOpposite" if class == DIRECTION => direction(vm, ordinal ^ 1),
        // The horizontal data value: SOUTH 0, WEST 1, NORTH 2, EAST 3, and -1 for UP and DOWN.
        "get2DDataValue" if class == DIRECTION => V::I(HORIZONTAL[o]),
        "toYRot" if class == DIRECTION => V::F(((HORIZONTAL[o] & 3) * 90) as f32),
        "getClockWise" if class == DIRECTION && HORIZONTAL[o] >= 0 => {
            let next = (HORIZONTAL[o] + 1) & 3;
            direction(
                vm,
                HORIZONTAL.iter().position(|&h| h == next).unwrap_or(0) as i32,
            )
        }
        "getCounterClockWise" if class == DIRECTION && HORIZONTAL[o] >= 0 => {
            let next = (HORIZONTAL[o] + 3) & 3;
            direction(
                vm,
                HORIZONTAL.iter().position(|&h| h == next).unwrap_or(0) as i32,
            )
        }
        "getAxis" if class == DIRECTION => {
            let axis = match o {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => 0,
            };
            enum_const(vm, AXIS, axis)
        }
        // Axis: X, Y, Z by ordinal.
        "choose" if class == AXIS => match desc {
            "(III)I" | "(DDD)D" | "(FFF)F" | "(JJJ)J" => args[1 + o],
            _ => return Err(fatal(format!("native {class}.{name}{desc}"))),
        },
        "isVertical" if class == AXIS => V::I(i32::from(o == 1)),
        "isHorizontal" if class == AXIS => V::I(i32::from(o != 1)),
        "getPlane" if class == AXIS => vm.get_static(
            "net/minecraft/core/Direction$Plane",
            if o == 1 { "VERTICAL" } else { "HORIZONTAL" },
        )?,
        "getPositive" if class == AXIS => direction(vm, [5, 1, 3][o]),
        "getNegative" if class == AXIS => direction(vm, [4, 0, 2][o]),
        "test" if class == AXIS => match nat(vm, args[1])? {
            Some(Nat::Enum { ordinal: d, .. }) => {
                let axis = match d {
                    0 | 1 => 1,
                    2 | 3 => 2,
                    _ => 0,
                };
                V::I(i32::from(axis == ordinal))
            }
            _ => V::I(0),
        },
        // Direction: positive along its axis for UP, SOUTH and EAST.
        "getAxisDirection" if class == DIRECTION => vm.get_static(
            "net/minecraft/core/Direction$AxisDirection",
            if o % 2 == 1 { "POSITIVE" } else { "NEGATIVE" },
        )?,
        "getNormal" | "getUnitVec3i" if class == DIRECTION => {
            // A real Vec3i of the jar, so its code reads x, y and z.
            let (_, x, y, z) = DIRECTIONS[o];
            let v = vm.new_instance("net/minecraft/core/Vec3i")?;
            vm.invoke_special_pub(
                "net/minecraft/core/Vec3i",
                "<init>",
                "(III)V",
                vec![v, V::I(x), V::I(y), V::I(z)],
            )?;
            v
        }
        "getRotation" if class == DIRECTION => vm.alloc(Obj::Nat(Nat::Inert)),
        "getName" if class == DIRECTION => {
            let text = names[o].to_lowercase();
            vm.string(&text)
        }
        _ => return Err(fatal(format!("native {class}.{name}{desc}"))),
    })
}

// ---- lambdas and invokedynamic -----------------------------------------------------------------------------

/// Calls a lambda's implementation with `args` (the functional method's arguments).
pub fn run_lambda(vm: &mut Vm, lambda: &Lambda, args: &[V]) -> Res<V> {
    let mut all = lambda.captured.clone();
    all.extend_from_slice(args);
    // Unbox an argument the implementation takes as a primitive.
    let kinds = arg_kinds(&lambda.desc);
    let receiver = usize::from(matches!(lambda.kind, 5 | 7 | 9));
    for (i, &kind) in kinds.iter().enumerate() {
        if let Some(slot) = all.get_mut(i + receiver) {
            if kind != b'L' {
                let inner = unbox(vm, *slot)?;
                *slot = inner;
            }
        }
    }
    let result = match lambda.kind {
        // Function.identity() and UnaryOperator.identity().
        0 => return Ok(all.first().copied().unwrap_or(V::N)),
        // A supplier of an empty insertion-ordered map (Guava's immutable maps keep insertion order).
        1 => return new_lmap(vm, Vec::new()),
        // Combined functions (Predicate.or ...): captured holds this function, then the others.
        10 | 11 => {
            let (f, g) = (lambda.captured[0], lambda.captured[1]);
            let x = vm.call_function(f, "test", args)?.i()? != 0;
            let both = if lambda.kind == 10 {
                x || vm.call_function(g, "test", args)?.i()? != 0
            } else {
                x && vm.call_function(g, "test", args)?.i()? != 0
            };
            return Ok(V::I(i32::from(both)));
        }
        12 => {
            let x = vm.call_function(lambda.captured[0], "test", args)?.i()? != 0;
            return Ok(V::I(i32::from(!x)));
        }
        13 => {
            let y = vm.call_function(lambda.captured[0], "apply", args)?;
            return vm.call_function(lambda.captured[1], "apply", &[y]);
        }
        14 => {
            let y = vm.call_function(lambda.captured[1], "apply", args)?;
            return vm.call_function(lambda.captured[0], "apply", &[y]);
        }
        15 => {
            vm.call_function(lambda.captured[0], "accept", args)?;
            vm.call_function(lambda.captured[1], "accept", args)?;
            return Ok(V::N);
        }
        16 => {
            let swapped: Vec<V> = args.iter().rev().copied().collect();
            return vm.call_function(lambda.captured[0], "compare", &swapped);
        }
        17 => {
            let c = vm.call_function(lambda.captured[0], "compare", args)?.i()?;
            return if c != 0 {
                Ok(V::I(c))
            } else {
                vm.call_function(lambda.captured[1], "compare", args)
            };
        }
        // A consumer that adds what it is given to the list it holds (StreamSupport draining a spliterator).
        2 => {
            let item = all.get(1).copied().unwrap_or(V::N);
            if let Obj::Nat(Nat::List(items)) = vm.obj_mut(all[0])? {
                items.push(item);
            }
            return Ok(V::N);
        }
        6 => vm.invoke_static(&lambda.class, &lambda.name, &lambda.desc, all)?,
        5 | 9 => vm.invoke_virtual(&lambda.class, &lambda.name, &lambda.desc, all)?,
        7 => {
            let class = vm
                .class(&lambda.class)?
                .ok_or_else(|| fatal(format!("no class {}", lambda.class)))?;
            let method = class
                .method(&lambda.name, &lambda.desc)
                .ok_or_else(|| fatal(format!("no method {}.{}", lambda.class, lambda.name)))?
                as *const crate::class::Method;
            // SAFETY: as in Vm::invoke_static.
            vm.call(&class, unsafe { &*method }, all)?
        }
        8 => {
            let obj = if vm.class(&lambda.class)?.is_some() {
                vm.new_instance(&lambda.class)?
            } else {
                vm.alloc(Obj::Blank(lambda.class.clone()))
            };
            let mut with = vec![obj];
            with.extend(all);
            vm.invoke_virtual_special_init(&lambda.class, &lambda.desc, with)?;
            obj
        }
        other => return Err(fatal(format!("lambda of method handle kind {other}"))),
    };
    // Box a primitive result the interface returns as an object.
    let ret = return_kind(&lambda.desc);
    if ret != b'L' && ret != b'V' && return_kind(&lambda.erased) == b'L' {
        return Ok(boxed(vm, result));
    }
    Ok(result)
}

impl Vm<'_> {
    /// `new C(args)` of a lambda's constructor reference.
    pub fn invoke_virtual_special_init(
        &mut self,
        class: &str,
        desc: &str,
        args: Vec<V>,
    ) -> Res<()> {
        if let Obj::Blank(c) = self.obj(args[0])? {
            let c = c.clone();
            let made = construct(self, &c, desc, &args[1..])?;
            *self.obj_mut(args[0])? = made;
            return Ok(());
        }
        let class = self
            .class(class)?
            .ok_or_else(|| fatal(format!("no class {class}")))?;
        let method = class
            .method("<init>", desc)
            .ok_or_else(|| fatal(format!("no constructor {}{desc}", class.name)))?
            as *const crate::class::Method;
        // SAFETY: as in Vm::invoke_static.
        self.call(&class, unsafe { &*method }, args)?;
        Ok(())
    }
}

fn handle(class: &Class, index: u16) -> Res<(u8, Rc<str>, Rc<str>, Rc<str>)> {
    match class.cp.get(usize::from(index)) {
        Some(Cp::MethodHandle(kind, member)) => {
            let (owner, name, desc) = class.member(*member).map_err(fatal)?;
            Ok((*kind, owner, name, desc))
        }
        other => Err(fatal(format!("expected a method handle, got {other:?}"))),
    }
}

fn method_type(class: &Class, index: u16) -> Res<Rc<str>> {
    match class.cp.get(usize::from(index)) {
        Some(Cp::MethodType(desc)) => class.utf8(*desc).map_err(fatal),
        other => Err(fatal(format!("expected a method type, got {other:?}"))),
    }
}

pub fn invoke_dynamic(
    vm: &mut Vm,
    class: &Rc<Class>,
    bootstrap: u16,
    name: &str,
    desc: &str,
    args: Vec<V>,
) -> Res<V> {
    let bsm = class
        .bootstrap
        .get(usize::from(bootstrap))
        .ok_or_else(|| fatal("missing bootstrap method"))?;
    let (_, owner, bsm_name, _) = handle(class, bsm.method)?;
    match (&*owner, &*bsm_name) {
        ("java/lang/invoke/LambdaMetafactory", "metafactory" | "altMetafactory") => {
            let erased = method_type(class, bsm.args[0])?;
            let (kind, impl_class, impl_name, impl_desc) = handle(class, bsm.args[1])?;
            Ok(vm.alloc(Obj::Nat(Nat::Lambda(Lambda {
                kind,
                class: impl_class,
                name: impl_name,
                desc: impl_desc,
                captured: args,
                erased,
            }))))
        }
        ("java/lang/invoke/StringConcatFactory", "makeConcatWithConstants") => {
            let recipe = match class.cp.get(usize::from(bsm.args[0])) {
                Some(Cp::Str(s)) => class.utf8(*s).map_err(fatal)?,
                _ => return Err(fatal("string concatenation without a recipe")),
            };
            let kinds = arg_kinds(desc);
            let mut constants = bsm.args[1..].iter();
            let mut next = 0;
            let mut out = String::new();
            for c in recipe.chars() {
                match c {
                    '\u{1}' => {
                        let text = to_text(vm, args[next], kinds[next])?;
                        out.push_str(&text);
                        next += 1;
                    }
                    '\u{2}' => {
                        let index = *constants
                            .next()
                            .ok_or_else(|| fatal("missing concatenation constant"))?;
                        match class.cp.get(usize::from(index)) {
                            Some(Cp::Str(s)) => out.push_str(&class.utf8(*s).map_err(fatal)?),
                            Some(Cp::Int(i)) => out.push_str(&i.to_string()),
                            other => {
                                return Err(fatal(format!("concatenation constant {other:?}")));
                            }
                        }
                    }
                    other => out.push(other),
                }
            }
            Ok(vm.string(&out))
        }
        ("java/lang/runtime/ObjectMethods", "bootstrap") => {
            record_method(vm, class, name, &bsm.args, &args)
        }
        _ => Err(fatal(format!("invokedynamic bootstrap {owner}.{bsm_name}"))),
    }
}

/// A record's toString, hashCode or equals, from its components.
fn record_method(vm: &mut Vm, class: &Class, name: &str, bsm_args: &[u16], args: &[V]) -> Res<V> {
    let record = match class.cp.get(usize::from(bsm_args[0])) {
        Some(Cp::Class(n)) => class.utf8(*n).map_err(fatal)?,
        _ => return Err(fatal("record method without its class")),
    };
    let names = match class.cp.get(usize::from(bsm_args[1])) {
        Some(Cp::Str(s)) => class.utf8(*s).map_err(fatal)?,
        _ => Rc::from(""),
    };
    let components: Vec<(String, Rc<str>)> = bsm_args[2..]
        .iter()
        .map(|&h| handle(class, h).map(|(_, _, field, desc)| (field.to_string(), desc)))
        .collect::<Res<_>>()?;
    let _ = names;
    let this = args[0];
    match name {
        "toString" => {
            let simple = record
                .rsplit(['/', '$'])
                .next()
                .unwrap_or(&record)
                .to_owned();
            let mut parts = Vec::new();
            for (field, desc) in &components {
                let v = vm.field(this, field)?;
                let kind = desc.as_bytes()[0];
                parts.push(format!(
                    "{field}={}",
                    to_text(vm, v, if kind == b'[' { b'L' } else { kind })?
                ));
            }
            let text = format!("{simple}[{}]", parts.join(", "));
            Ok(vm.string(&text))
        }
        "hashCode" => {
            let mut h = 0i32;
            for (field, _) in &components {
                let v = vm.field(this, field)?;
                let fh = match v {
                    V::I(i) => i,
                    V::F(f) => {
                        if f.is_nan() {
                            0x7fc0_0000
                        } else {
                            f.to_bits() as i32
                        }
                    }
                    V::J(j) => (j ^ (j >> 32)) as i32,
                    V::D(d) => {
                        let b = d.to_bits() as i64;
                        (b ^ (b >> 32)) as i32
                    }
                    V::N => 0,
                    V::R(_) => vm
                        .invoke_virtual("java/lang/Object", "hashCode", "()I", vec![v])?
                        .i()?,
                };
                h = h.wrapping_mul(31).wrapping_add(fh);
            }
            Ok(V::I(h))
        }
        "equals" => {
            let other = args[1];
            if other == V::N || !vm.instance_of(other, &record)? {
                return Ok(V::I(0));
            }
            for (field, _) in &components {
                let (a, b) = (vm.field(this, field)?, vm.field(other, field)?);
                let same = match (a, b) {
                    (V::F(x), V::F(y)) => x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()),
                    (V::R(_), _) | (_, V::R(_)) => equals(vm, a, b)?,
                    _ => a == b,
                };
                if !same {
                    return Ok(V::I(0));
                }
            }
            Ok(V::I(1))
        }
        other => Err(fatal(format!("record method {other}"))),
    }
}

#[allow(dead_code)]
fn unused(_: Thrown) {}

fn bit_get(words: &[u64], i: usize) -> bool {
    words.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 == 1)
}

fn bit_put(words: &mut Vec<u64>, i: usize, on: bool) {
    if i / 64 >= words.len() {
        if !on {
            return;
        }
        words.resize(i / 64 + 1, 0);
    }
    if on {
        words[i / 64] |= 1 << (i % 64);
    } else {
        words[i / 64] &= !(1 << (i % 64));
    }
}

/// java.util.BitSet's methods (VoxelShape's storage).
fn bitset_method(
    vm: &mut Vm,
    recv: V,
    mut words: Vec<u64>,
    name: &str,
    desc: &str,
    args: &[V],
) -> Res<V> {
    let a = |i: usize| args[i];
    let idx = |v: V| -> Res<usize> { Ok(v.i()?.max(0) as usize) };
    let len = |w: &[u64]| -> usize {
        w.iter()
            .rposition(|&x| x != 0)
            .map_or(0, |i| i * 64 + 64 - w[i].leading_zeros() as usize)
    };
    let mut changed = false;
    let out = match (name, desc) {
        ("get", "(I)Z") => V::I(i32::from(bit_get(&words, idx(a(1))?))),
        ("set", "(I)V") => {
            bit_put(&mut words, idx(a(1))?, true);
            changed = true;
            V::N
        }
        ("set", "(IZ)V") => {
            bit_put(&mut words, idx(a(1))?, a(2).i()? != 0);
            changed = true;
            V::N
        }
        ("set", "(II)V") | ("clear", "(II)V") | ("set", "(IIZ)V") => {
            let on = name == "set" && (desc == "(II)V" || a(3).i()? != 0);
            for i in idx(a(1))?..idx(a(2))? {
                bit_put(&mut words, i, on);
            }
            changed = true;
            V::N
        }
        ("clear", "(I)V") => {
            bit_put(&mut words, idx(a(1))?, false);
            changed = true;
            V::N
        }
        ("clear", "()V") => {
            words.clear();
            changed = true;
            V::N
        }
        ("nextSetBit", _) => {
            let from = idx(a(1))?;
            V::I(
                (from..len(&words))
                    .find(|&i| bit_get(&words, i))
                    .map_or(-1, |i| i as i32),
            )
        }
        ("nextClearBit", _) => {
            let from = idx(a(1))?;
            V::I((from..).find(|&i| !bit_get(&words, i)).unwrap_or(from) as i32)
        }
        ("isEmpty", _) => V::I(i32::from(words.iter().all(|&w| w == 0))),
        ("cardinality", _) => V::I(words.iter().map(|w| w.count_ones() as i32).sum()),
        ("length", _) => V::I(len(&words) as i32),
        ("size", _) => V::I((words.len() * 64) as i32),
        ("clone", _) => return Ok(vm.alloc(Obj::Nat(Nat::Bits(words)))),
        ("or" | "and" | "andNot" | "xor", _) => {
            let other = match vm.obj(a(1))? {
                Obj::Nat(Nat::Bits(o)) => o.clone(),
                _ => Vec::new(),
            };
            let n = words.len().max(other.len());
            words.resize(n, 0);
            for (i, w) in words.iter_mut().enumerate() {
                let o = other.get(i).copied().unwrap_or(0);
                *w = match name {
                    "or" => *w | o,
                    "and" => *w & o,
                    "andNot" => *w & !o,
                    _ => *w ^ o,
                };
            }
            changed = true;
            V::N
        }
        ("equals", _) => {
            let other = match vm.obj(a(1))? {
                Obj::Nat(Nat::Bits(o)) => Some(o.clone()),
                _ => None,
            };
            V::I(i32::from(other.is_some_and(|o| {
                let n = words.len().max(o.len());
                (0..n).all(|i| words.get(i).copied().unwrap_or(0) == o.get(i).copied().unwrap_or(0))
            })))
        }
        ("hashCode", _) => {
            // BitSet.hashCode: 1234, each word times its index + 1 folded in, then the halves.
            let mut h: i64 = 1234;
            for (i, &w) in words.iter().enumerate().rev() {
                h ^= (w as i64).wrapping_mul(i as i64 + 1);
            }
            V::I(((h >> 32) ^ h) as i32)
        }
        _ => return Err(fatal(format!("native BitSet.{name}{desc}"))),
    };
    if changed {
        if let Obj::Nat(Nat::Bits(w)) = vm.obj_mut(recv)? {
            *w = words;
        }
    }
    Ok(out)
}

// ---- a small regular expression subset ---------------------------------------------------------------------

/// One element of a pattern: what one character must be, and how many times.
struct Atom {
    set: Vec<(char, char)>,
    negated: bool,
    any: bool,
    min: usize,
    max: usize,
}

/// Parses the subset the game's name checks use: literals, escapes, `.`, `[...]` (ranges, `^`), `*` `+` `?`,
/// and `^`/`$` at the ends. Anything else is refused, so a pattern is never matched wrongly.
fn regex_parse(p: &str) -> Res<(Vec<Atom>, bool, bool)> {
    let mut chars: Vec<char> = p.chars().collect();
    let start = chars.first() == Some(&'^');
    if start {
        chars.remove(0);
    }
    let end = chars.last() == Some(&'$') && chars.len() >= 2 && chars[chars.len() - 2] != '\\'
        || chars == ['$'];
    if end {
        chars.pop();
    }
    let mut atoms = Vec::new();
    let mut i = 0;
    let escaped = |c: char| -> Res<Vec<(char, char)>> {
        Ok(match c {
            'd' => vec![('0', '9')],
            'w' => vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')],
            's' => vec![(' ', ' '), ('\t', '\r')],
            c if !c.is_alphanumeric() => vec![(c, c)],
            _ => return Err(fatal(format!("regex escape \\{c}"))),
        })
    };
    while i < chars.len() {
        let mut atom = Atom {
            set: Vec::new(),
            negated: false,
            any: false,
            min: 1,
            max: 1,
        };
        match chars[i] {
            '.' => atom.any = true,
            '\\' => {
                i += 1;
                atom.set = escaped(*chars.get(i).ok_or_else(|| fatal("regex ends in \\"))?)?;
            }
            '[' => {
                i += 1;
                if chars.get(i) == Some(&'^') {
                    atom.negated = true;
                    i += 1;
                }
                while chars.get(i).is_some_and(|&c| c != ']') {
                    let c = if chars[i] == '\\' {
                        i += 1;
                        let set = escaped(*chars.get(i).ok_or_else(|| fatal("regex ends in \\"))?)?;
                        if set.len() > 1 || set[0].0 != set[0].1 {
                            atom.set.extend(set);
                            i += 1;
                            continue;
                        }
                        set[0].0
                    } else {
                        chars[i]
                    };
                    if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|&d| d != ']')
                    {
                        atom.set.push((c, chars[i + 2]));
                        i += 3;
                    } else {
                        atom.set.push((c, c));
                        i += 1;
                    }
                }
                if chars.get(i) != Some(&']') {
                    return Err(fatal("regex class without ]"));
                }
            }
            '(' | ')' | '|' | '{' | '}' | '^' | '$' | '*' | '+' | '?' => {
                return Err(fatal(format!(
                    "regex {p} uses more than this interpreter knows"
                )));
            }
            c => atom.set.push((c, c)),
        }
        i += 1;
        match chars.get(i) {
            Some('*') => (atom.min, atom.max, i) = (0, usize::MAX, i + 1),
            Some('+') => (atom.min, atom.max, i) = (1, usize::MAX, i + 1),
            Some('?') => (atom.min, atom.max, i) = (0, 1, i + 1),
            _ => {}
        }
        atoms.push(atom);
    }
    Ok((atoms, start, end))
}

fn regex_one(atom: &Atom, c: char) -> bool {
    atom.any || (atom.set.iter().any(|&(lo, hi)| (lo..=hi).contains(&c)) != atom.negated)
}

/// Whether `atoms` match `text` from its start, to its end when `whole`; greedy with backtracking.
fn regex_at(atoms: &[Atom], text: &[char], whole: bool) -> bool {
    let Some((atom, rest)) = atoms.split_first() else {
        return !whole || text.is_empty();
    };
    let mut n = 0;
    while n < atom.max && n < text.len() && regex_one(atom, text[n]) {
        n += 1;
    }
    loop {
        if n >= atom.min && regex_at(rest, &text[n..], whole) {
            return true;
        }
        if n == 0 {
            return false;
        }
        n -= 1;
    }
}

/// Matcher.matches: the whole text.
fn regex_full(p: &str, t: &str) -> Res<bool> {
    let (atoms, _, _) = regex_parse(p)?;
    let text: Vec<char> = t.chars().collect();
    Ok(regex_at(&atoms, &text, true))
}

/// Matcher.find: anywhere, keeping the pattern's anchors.
fn regex_find(p: &str, t: &str) -> Res<bool> {
    let (atoms, start, end) = regex_parse(p)?;
    let text: Vec<char> = t.chars().collect();
    let last = if start { 0 } else { text.len() };
    Ok((0..=last).any(|i| regex_at(&atoms, &text[i..], end)))
}

/// a.compareTo(b) as Java answers it: Strings by UTF-16 units, boxed numbers by value, anything else by its own
/// compareTo.
fn java_compare(vm: &mut Vm, a: V, b: V) -> Res<i32> {
    if let (Ok(x), Ok(y)) = (vm.str_of(a), vm.str_of(b)) {
        let (x, y): (Vec<u16>, Vec<u16>) = (x.encode_utf16().collect(), y.encode_utf16().collect());
        for (p, q) in x.iter().zip(&y) {
            if p != q {
                return Ok(i32::from(*p) - i32::from(*q));
            }
        }
        return Ok(x.len() as i32 - y.len() as i32);
    }
    vm.invoke_virtual(
        "java/lang/Comparable",
        "compareTo",
        "(Ljava/lang/Object;)I",
        vec![a, b],
    )?
    .i()
}

/// Whether a jar class extends or implements one of the inert libraries (a game class that is a StreamCodec, a
/// Codec ...): a method it inherits from there does nothing, like the library itself.
fn inherits_inert(vm: &mut Vm, class: &str) -> Res<bool> {
    let mut queue = vec![Rc::<str>::from(class)];
    let mut seen = 0;
    while let Some(name) = queue.pop() {
        seen += 1;
        if seen > 64 {
            break;
        }
        if is_inert_library(&name) {
            return Ok(true);
        }
        if let Some(c) = vm.class(&name)? {
            queue.extend(c.super_name.iter().cloned());
            queue.extend(c.interfaces.iter().cloned());
        }
    }
    Ok(false)
}
