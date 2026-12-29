//! The prepared resources' `entity-models.json` (every entity model layer, baked: part tree, poses, textured
//! polygons), read from the player's own client jar on their device.
//!
//! The models are Mojang's designs and live in the jar as Java code, not data: `LayerDefinitions.createRoots()`
//! calls every model's builder, and `LayerDefinition.bakeRoot()` turns the cubes into polygons. `horizon-prepare`
//! runs them in a JVM (VanillaEntityModelExporter). This crate runs the same bytecode, from the jar the browser
//! downloaded from Mojang, in a small interpreter (`vm.rs`), with the Java library it needs done natively
//! (`natives.rs`), and writes the same JSON. Nothing of the models ships with Horizon.
mod class;
mod jar;
mod natives;
pub mod out;
mod vm;

use vm::{Obj, Thrown, V, Vm};

/// Where the game reads the file, under the resource root.
pub const FILE: &str = "entity-models.json";

const LAYERS: &str = "net/minecraft/client/model/geom/LayerDefinitions";
const LAYER: &str = "net/minecraft/client/model/geom/builders/LayerDefinition";

fn describe(e: Thrown, vm: &Vm) -> String {
    match e {
        Thrown::Fatal(m) => m,
        Thrown::Java(exc) => match vm.obj(exc) {
            Ok(Obj::Inst { class, fields }) => {
                let message = fields
                    .get("detailMessage")
                    .and_then(|&m| vm.str_of(m).ok())
                    .map(|m| m.to_string())
                    .unwrap_or_default();
                format!("{class}: {message}")
            }
            _ => "an exception".into(),
        },
    }
}

/// What reading the jar gave: the file, and the layers skipped because their code threw (as the exporter skips
/// them).
pub struct Models {
    pub json: Vec<u8>,
    pub layers: usize,
    pub skipped: Vec<String>,
}

/// `entity-models.json` from the bytes of the client jar.
pub fn entity_models_json(jar: &[u8]) -> Result<Models, String> {
    let jar = jar::Jar::open(jar)?;
    let mut vm = Vm::new(jar);
    let roots = vm
        .invoke_static(LAYERS, "createRoots", "()Ljava/util/Map;", Vec::new())
        .map_err(|e| format!("LayerDefinitions.createRoots: {}", describe(e, &vm)))?;
    let entries = natives::map_entries_pub(&vm, roots).map_err(|e| describe(e, &vm))?;
    let mut out = String::with_capacity(2_600_000);
    out.push('{');
    let mut layers = 0;
    let mut skipped = Vec::new();
    for (key, layer) in entries {
        let name = vm
            .invoke_virtual(
                "java/lang/Object",
                "toString",
                "()Ljava/lang/String;",
                vec![key],
            )
            .and_then(|t| vm.str_of(t))
            .map_err(|e| format!("a layer's name: {}", describe(e, &vm)))?;
        let part = match vm.invoke_virtual(
            LAYER,
            "bakeRoot",
            "()Lnet/minecraft/client/model/geom/ModelPart;",
            vec![layer],
        ) {
            Ok(part) => part,
            Err(Thrown::Java(exc)) => {
                skipped.push(format!("{name}: {}", describe(Thrown::Java(exc), &vm)));
                continue;
            }
            Err(e) => return Err(format!("{name}: {}", describe(e, &vm))),
        };
        // The exporter writes a layer only once all of it is written.
        let mut text = String::new();
        if let Err(e) = write_part(&mut vm, part, &mut text) {
            return Err(format!("{name}: {}", describe(e, &vm)));
        }
        if layers > 0 {
            out.push(',');
        }
        out::json_string(&mut out, &name);
        out.push(':');
        out.push_str(&text);
        layers += 1;
    }
    out.push('}');
    Ok(Models {
        json: out.into_bytes(),
        layers,
        skipped,
    })
}

/// A feasibility probe, not part of the page: runs the jar's own `SharedConstants.tryDetectVersion()` and
/// `Bootstrap.bootStrap()` (the start every table exporter needs) and returns where the interpreter stopped, or
/// `Ok(())` when the whole bootstrap ran.
pub fn bootstrap_probe(jar: &[u8], libraries: &[&[u8]]) -> Result<(), String> {
    let jar = jar::Jar::open_many(jar, libraries)?;
    natives::WITH_LIBRARIES.with(|w| w.set(true));
    let mut vm = Vm::new(jar);
    vm.budget = 200_000_000_000;
    for (class, name) in [
        ("net/minecraft/SharedConstants", "tryDetectVersion"),
        ("net/minecraft/server/Bootstrap", "bootStrap"),
    ] {
        vm.invoke_static(class, name, "()V", Vec::new())
            .map_err(|e| {
                let at = vm.trace.join(" <- ");
                format!("{class}.{name}: {} [thrown in {at}]", describe(e, &vm))
            })?;
    }
    eprintln!("bootstrap steps: {}", vm.steps());
    Ok(())
}

fn number(out: &mut String, f: f32) {
    out.push_str(&out::java_float(f));
}

/// A baked ModelPart as VanillaEntityModelExporter writes it: pose, polygons, normals, children.
fn write_part(vm: &mut Vm, part: V, out: &mut String) -> vm::Res<()> {
    out.push_str("{\"pose\":[");
    for (i, field) in [
        "x", "y", "z", "xRot", "yRot", "zRot", "xScale", "yScale", "zScale",
    ]
    .iter()
    .enumerate()
    {
        if i > 0 {
            out.push(',');
        }
        number(out, vm.field(part, field)?.f()?);
    }
    out.push_str("],\"polygons\":[");
    let cubes = vm.field(part, "cubes")?;
    let mut normals = Vec::new();
    let mut first = true;
    for cube in natives::elements(vm, cubes)? {
        let polygons = vm.field(cube, "polygons")?;
        for polygon in natives::elements(vm, polygons)? {
            if !first {
                out.push(',');
            }
            first = false;
            out.push('[');
            let vertices = vm.field(polygon, "vertices")?;
            for (i, vertex) in natives::elements(vm, vertices)?.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('[');
                for (j, field) in ["x", "y", "z", "u", "v"].iter().enumerate() {
                    if j > 0 {
                        out.push(',');
                    }
                    let f = vm.field(vertex, field)?.f()?;
                    // Degenerate faces have NaN UVs: the exporter writes them as 0.
                    number(out, if f.is_finite() { f } else { 0.0 });
                }
                out.push(']');
            }
            out.push(']');
            let normal = vm.field(polygon, "normal")?;
            normals.push([
                vm.invoke_virtual("org/joml/Vector3fc", "x", "()F", vec![normal])?
                    .f()?,
                vm.invoke_virtual("org/joml/Vector3fc", "y", "()F", vec![normal])?
                    .f()?,
                vm.invoke_virtual("org/joml/Vector3fc", "z", "()F", vec![normal])?
                    .f()?,
            ]);
        }
    }
    out.push_str("],\"normals\":[");
    for (i, n) in normals.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push('[');
        number(out, n[0]);
        out.push(',');
        number(out, n[1]);
        out.push(',');
        number(out, n[2]);
        out.push(']');
    }
    out.push_str("],\"children\":{");
    let children = vm.field(part, "children")?;
    for (i, (name, child)) in natives::map_entries_pub(vm, children)?
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            out.push(',');
        }
        let name = vm.str_of(name)?;
        out::json_string(out, &name);
        out.push(':');
        write_part(vm, child, out)?;
    }
    out.push_str("}}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use natives::{JMap, Key, java_hash};

    /// The order of a HashMap of model part names, worked out by hand from Java's rules (String.hashCode, the
    /// spread hash, the table size): the six humanoid parts in a default map, and copied with putAll, whose
    /// smaller table (8 for six entries) gives another order. Not derived from the code under test.
    #[test]
    fn hash_map_order_is_javas() {
        let names = [
            "head",
            "body",
            "right_arm",
            "left_arm",
            "right_leg",
            "left_leg",
        ];
        let key = |s: &str| {
            let h = java_hash(s);
            (Key::Str(s.into()), h ^ ((h as u32) >> 16) as i32)
        };
        let order = |map: &JMap, vm_names: &[&str]| -> Vec<String> {
            map.entries()
                .into_iter()
                .map(|(k, _)| match k {
                    V::I(i) => vm_names[i as usize].to_string(),
                    _ => unreachable!(),
                })
                .collect()
        };
        let mut map = JMap::new();
        for (i, name) in names.iter().enumerate() {
            let (k, h) = key(name);
            map.put(k, h, V::I(i as i32), V::N);
        }
        assert_eq!(
            order(&map, &names),
            [
                "head",
                "right_arm",
                "left_leg",
                "left_arm",
                "right_leg",
                "body"
            ]
        );
        let mut copy = JMap::new();
        copy.put_all(
            map.entries()
                .into_iter()
                .map(|(k, v)| {
                    let (key, hash) = key(names[k.i().unwrap() as usize]);
                    (key, hash, k, v)
                })
                .collect(),
        );
        assert_eq!(
            order(&copy, &names),
            [
                "head",
                "right_arm",
                "left_leg",
                "body",
                "left_arm",
                "right_leg"
            ]
        );
    }

    fn local(path: &str) -> Option<Vec<u8>> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.local")
                .join(path),
        )
        .ok()
    }

    /// The real oracle: Mojang's 26.3 client jar in, the file VanillaEntityModelExporter wrote out, byte for byte.
    /// Skipped on a checkout without them. Exact on the machine the export was made on: Math.sin and Math.cos
    /// differ in the last bit between CPU families in HotSpot, and horizon_core::jmath follows each.
    #[test]
    fn matches_the_java_exporter_byte_for_byte() {
        let (Some(jar), Some(expected)) = (
            local("minecraft/26.3/jars/client.jar"),
            local("horizon-client/26.3/entity-models.json"),
        ) else {
            eprintln!("skipped: no client jar or prepared entity-models.json");
            return;
        };
        let started = std::time::Instant::now();
        let made = entity_models_json(&jar).unwrap_or_else(|e| panic!("{e}"));
        eprintln!(
            "{} layers, {} skipped, {} bytes in {:?}",
            made.layers,
            made.skipped.len(),
            made.json.len(),
            started.elapsed()
        );
        for s in &made.skipped {
            eprintln!("  skipped {s}");
        }
        if let Some(path) = std::env::var_os("HORIZON_MODELS_OUT") {
            std::fs::write(path, &made.json).unwrap();
        }
        if made.json != expected {
            let at = made
                .json
                .iter()
                .zip(&expected)
                .position(|(a, b)| a != b)
                .unwrap_or(made.json.len().min(expected.len()));
            let near = |b: &[u8]| {
                String::from_utf8_lossy(&b[at.saturating_sub(150)..(at + 100).min(b.len())])
                    .into_owned()
            };
            panic!(
                "differs at byte {at} (made {}, java {}):\n made {}\n java {}",
                made.json.len(),
                expected.len(),
                near(&made.json),
                near(&expected)
            );
        }
    }
}
