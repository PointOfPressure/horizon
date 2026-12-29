//! Java class files, as far as the interpreter needs them: the constant pool, fields, methods with their code and
//! exception tables, and the bootstrap methods of `invokedynamic`.
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Cp {
    Empty,
    Utf8(Rc<str>),
    Int(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Class(u16),
    Str(u16),
    /// Field, method or interface method: class, name-and-type.
    Member(u16, u16),
    NameType(u16, u16),
    MethodHandle(u8, u16),
    MethodType(u16),
    /// Dynamic constant or invokedynamic: bootstrap index, name-and-type.
    Dynamic(u16, u16),
    Other,
}

pub struct Handler {
    pub start: usize,
    pub end: usize,
    pub handler: usize,
    /// 0 catches everything.
    pub catch: u16,
}

pub struct Code {
    pub max_locals: usize,
    pub code: Rc<[u8]>,
    pub handlers: Vec<Handler>,
}

pub struct Method {
    pub name: Rc<str>,
    pub desc: Rc<str>,
    pub access: u16,
    pub code: Option<Rc<Code>>,
}

pub struct Field {
    pub name: Rc<str>,
    pub desc: Rc<str>,
    pub access: u16,
    pub constant: Option<u16>,
}

pub struct Bootstrap {
    pub method: u16,
    pub args: Vec<u16>,
}

pub struct Class {
    pub name: Rc<str>,
    pub super_name: Option<Rc<str>>,
    pub interfaces: Vec<Rc<str>>,
    pub cp: Vec<Cp>,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    pub bootstrap: Vec<Bootstrap>,
}

pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_ABSTRACT: u16 = 0x0400;

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bytes(&mut self, n: usize) -> Result<&[u8], String> {
        let out = self
            .b
            .get(self.at..self.at + n)
            .ok_or("class file ends early")?;
        self.at += n;
        Ok(out)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Java's "modified UTF-8": as UTF-8, but NUL is two bytes and characters beyond the BMP are surrogate pairs.
fn modified_utf8(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            let mut units = Vec::new();
            let mut i = 0;
            while i < b.len() {
                let c = b[i];
                if c < 0x80 {
                    units.push(u16::from(c));
                    i += 1;
                } else if c & 0xe0 == 0xc0 && i + 1 < b.len() {
                    units.push((u16::from(c & 0x1f) << 6) | u16::from(b[i + 1] & 0x3f));
                    i += 2;
                } else if i + 2 < b.len() {
                    units.push(
                        (u16::from(c & 0x0f) << 12)
                            | (u16::from(b[i + 1] & 0x3f) << 6)
                            | u16::from(b[i + 2] & 0x3f),
                    );
                    i += 3;
                } else {
                    i += 1;
                }
            }
            String::from_utf16_lossy(&units)
        }
    }
}

impl Class {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader { b: bytes, at: 0 };
        if r.u32()? != 0xCAFE_BABE {
            return Err("not a class file".into());
        }
        r.bytes(4)?;
        let count = usize::from(r.u16()?);
        let mut cp = vec![Cp::Empty];
        while cp.len() < count {
            let tag = r.u8()?;
            let entry = match tag {
                1 => {
                    let len = usize::from(r.u16()?);
                    Cp::Utf8(modified_utf8(r.bytes(len)?).into())
                }
                3 => Cp::Int(r.u32()? as i32),
                4 => Cp::Float(f32::from_bits(r.u32()?)),
                5 => {
                    let hi = u64::from(r.u32()?);
                    let lo = u64::from(r.u32()?);
                    Cp::Long(((hi << 32) | lo) as i64)
                }
                6 => {
                    let hi = u64::from(r.u32()?);
                    let lo = u64::from(r.u32()?);
                    Cp::Double(f64::from_bits((hi << 32) | lo))
                }
                7 => Cp::Class(r.u16()?),
                8 => Cp::Str(r.u16()?),
                9..=11 => Cp::Member(r.u16()?, r.u16()?),
                12 => Cp::NameType(r.u16()?, r.u16()?),
                15 => Cp::MethodHandle(r.u8()?, r.u16()?),
                16 => Cp::MethodType(r.u16()?),
                17 | 18 => Cp::Dynamic(r.u16()?, r.u16()?),
                19 | 20 => {
                    r.u16()?;
                    Cp::Other
                }
                other => return Err(format!("constant pool tag {other}")),
            };
            let wide = matches!(entry, Cp::Long(_) | Cp::Double(_));
            cp.push(entry);
            if wide {
                cp.push(Cp::Empty);
            }
        }
        r.u16()?;
        let this = r.u16()?;
        let sup = r.u16()?;
        let mut class = Class {
            name: "".into(),
            super_name: None,
            interfaces: Vec::new(),
            cp,
            fields: Vec::new(),
            methods: Vec::new(),
            bootstrap: Vec::new(),
        };
        class.name = class.class_name(this)?;
        if sup != 0 {
            class.super_name = Some(class.class_name(sup)?);
        }
        for _ in 0..r.u16()? {
            let index = r.u16()?;
            let name = class.class_name(index)?;
            class.interfaces.push(name);
        }
        for _ in 0..r.u16()? {
            let access = r.u16()?;
            let name = class.utf8(r.u16()?)?;
            let desc = class.utf8(r.u16()?)?;
            let mut constant = None;
            for _ in 0..r.u16()? {
                let attr = class.utf8(r.u16()?)?;
                let len = r.u32()? as usize;
                let body = r.bytes(len)?;
                if &*attr == "ConstantValue" && body.len() == 2 {
                    constant = Some(u16::from_be_bytes([body[0], body[1]]));
                }
            }
            class.fields.push(Field {
                name,
                desc,
                access,
                constant,
            });
        }
        for _ in 0..r.u16()? {
            let access = r.u16()?;
            let name = class.utf8(r.u16()?)?;
            let desc = class.utf8(r.u16()?)?;
            let mut code = None;
            for _ in 0..r.u16()? {
                let attr = class.utf8(r.u16()?)?;
                let len = r.u32()? as usize;
                let body = r.bytes(len)?;
                if &*attr == "Code" {
                    code = Some(Rc::new(parse_code(body)?));
                }
            }
            class.methods.push(Method {
                name,
                desc,
                access,
                code,
            });
        }
        for _ in 0..r.u16()? {
            let attr = class.utf8(r.u16()?)?;
            let len = r.u32()? as usize;
            let body = r.bytes(len)?;
            if &*attr == "BootstrapMethods" {
                let mut b = Reader { b: body, at: 0 };
                for _ in 0..b.u16()? {
                    let method = b.u16()?;
                    let args = (0..b.u16()?).map(|_| b.u16()).collect::<Result<_, _>>()?;
                    class.bootstrap.push(Bootstrap { method, args });
                }
            }
        }
        Ok(class)
    }

    pub fn utf8(&self, index: u16) -> Result<Rc<str>, String> {
        match self.cp.get(usize::from(index)) {
            Some(Cp::Utf8(s)) => Ok(s.clone()),
            _ => Err(format!("{}: constant {index} is not text", self.name)),
        }
    }

    pub fn class_name(&self, index: u16) -> Result<Rc<str>, String> {
        match self.cp.get(usize::from(index)) {
            Some(Cp::Class(name)) => self.utf8(*name),
            _ => Err(format!("{}: constant {index} is not a class", self.name)),
        }
    }

    /// A name-and-type: (name, descriptor).
    pub fn name_type(&self, index: u16) -> Result<(Rc<str>, Rc<str>), String> {
        match self.cp.get(usize::from(index)) {
            Some(Cp::NameType(n, d)) => Ok((self.utf8(*n)?, self.utf8(*d)?)),
            _ => Err(format!(
                "{}: constant {index} is not a name and type",
                self.name
            )),
        }
    }

    /// A field or method reference: (class, name, descriptor).
    pub fn member(&self, index: u16) -> Result<(Rc<str>, Rc<str>, Rc<str>), String> {
        match self.cp.get(usize::from(index)) {
            Some(Cp::Member(c, nt)) => {
                let (name, desc) = self.name_type(*nt)?;
                Ok((self.class_name(*c)?, name, desc))
            }
            _ => Err(format!("{}: constant {index} is not a member", self.name)),
        }
    }

    pub fn method(&self, name: &str, desc: &str) -> Option<&Method> {
        self.methods
            .iter()
            .find(|m| &*m.name == name && &*m.desc == desc)
    }
}

fn parse_code(body: &[u8]) -> Result<Code, String> {
    let mut r = Reader { b: body, at: 0 };
    r.u16()?;
    let max_locals = usize::from(r.u16()?);
    let len = r.u32()? as usize;
    let code: Rc<[u8]> = r.bytes(len)?.into();
    let mut handlers = Vec::new();
    for _ in 0..r.u16()? {
        handlers.push(Handler {
            start: usize::from(r.u16()?),
            end: usize::from(r.u16()?),
            handler: usize::from(r.u16()?),
            catch: r.u16()?,
        });
    }
    Ok(Code {
        max_locals,
        code,
        handlers,
    })
}

/// The argument kinds of a method descriptor, one per argument: 'J' and 'D' are the two-slot ones.
pub fn arg_kinds(desc: &str) -> Vec<u8> {
    let b = desc.as_bytes();
    let mut out = Vec::new();
    let mut i = 1;
    while i < b.len() && b[i] != b')' {
        let start = i;
        while b[i] == b'[' {
            i += 1;
        }
        if b[i] == b'L' {
            while b[i] != b';' {
                i += 1;
            }
        }
        i += 1;
        out.push(if b[start] == b'[' { b'L' } else { b[start] });
    }
    out
}

/// The return kind of a method descriptor: b'V' for void.
pub fn return_kind(desc: &str) -> u8 {
    let after = &desc[desc.find(')').map_or(0, |i| i + 1)..];
    match after.as_bytes().first() {
        Some(b'[') => b'L',
        Some(&c) => c,
        None => b'V',
    }
}
