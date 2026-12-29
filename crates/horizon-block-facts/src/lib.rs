//! The prepared resources' `facts.json` (every vanilla block state, in state-id order), made without
//! Java.
//!
//! `horizon-prepare` writes `facts.json` by running a Java exporter on Mojang's server jar. Its
//! content is fixed by a small table (`table.rs`): the blocks in registration order, each with its
//! properties and default state. This crate makes the same file from that table, byte for byte, so
//! the browser client can have it without a JVM: the player's own download from Mojang supplies the
//! assets, this supplies the block list.
//!
//! The rules, as vanilla's `StateDefinition` and the exporter apply them:
//! - a block's properties are sorted by name; its states are every combination of their values,
//!   the last property changing fastest, each property's values in their declared order;
//! - state ids count up from 0 across the blocks in order;
//! - a state holds a fluid when it is `waterlogged=true`, or its block is always a fluid ([`FLUIDS`]);
//! - the air states are the three air blocks ([`AIR`]);
//! - the text is Gson's: `=` is written `\u003d`, a state's properties object lists them in
//!   reverse name order, and `defaults` is sorted by block id.
mod table;

use table::{BLOCKS, PROPERTIES};

/// Where the game reads the file, under the resource root.
pub const FILE: &str = "facts.json";

/// The blocks whose every state holds a fluid; the others hold one when `waterlogged=true`.
const FLUIDS: [&str; 7] = [
    "minecraft:bubble_column",
    "minecraft:kelp",
    "minecraft:kelp_plant",
    "minecraft:lava",
    "minecraft:seagrass",
    "minecraft:tall_seagrass",
    "minecraft:water",
];

/// The air blocks.
const AIR: [&str; 3] = ["minecraft:air", "minecraft:cave_air", "minecraft:void_air"];

/// The size `facts.json` has for this table, to reserve once.
const RESERVE: usize = 10_900_000;

/// `facts.json`, as `horizon-prepare`'s exporter writes it.
pub fn facts_json() -> Vec<u8> {
    let mut out = Vec::with_capacity(RESERVE);
    out.extend_from_slice(br#"{"states":["#);
    let mut defaults: Vec<(&str, usize)> = Vec::with_capacity(BLOCKS.len());
    let mut id = 0usize;
    let mut first = true;
    for &(name, used, default) in BLOCKS {
        let properties: Vec<(&str, &[&str])> =
            used.iter().map(|&i| PROPERTIES[usize::from(i)]).collect();
        let air = AIR.contains(&name);
        let always_fluid = FLUIDS.contains(&name);
        // A mixed-radix counter over the property values, the last one fastest.
        let mut at = vec![0usize; properties.len()];
        let count: usize = properties.iter().map(|(_, values)| values.len()).product();
        for _ in 0..count {
            if !first {
                out.push(b',');
            }
            first = false;
            let value = |p: usize| properties[p].1[at[p]];
            let waterlogged = properties
                .iter()
                .position(|(n, _)| *n == "waterlogged")
                .is_some_and(|p| value(p) == "true");
            state_row(
                &mut out,
                name,
                air,
                always_fluid || waterlogged,
                &properties,
                &at,
            );
            for p in (0..at.len()).rev() {
                at[p] += 1;
                if at[p] < properties[p].1.len() {
                    break;
                }
                at[p] = 0;
            }
        }
        defaults.push((name, id + usize::from(default)));
        id += count;
    }
    out.extend_from_slice(br#"],"defaults":{"#);
    defaults.sort_unstable_by_key(|&(name, _)| name);
    for (i, (name, state)) in defaults.iter().enumerate() {
        if i > 0 {
            out.push(b',');
        }
        out.push(b'"');
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b"\":");
        out.extend_from_slice(state.to_string().as_bytes());
    }
    out.extend_from_slice(b"}}");
    out
}

/// Where the world generator reads each state's `[air, fluid]`, under the resource root.
pub const FLAGS_FILE: &str = "worldgen/block_flags.json";

/// `worldgen/block_flags.json`: every state's `[air, fluid]` in state-id order, as horizon-prepare
/// writes it from `facts.json` (compact).
pub fn block_flags_json() -> Vec<u8> {
    let mut out = Vec::with_capacity(500_000);
    out.push(b'[');
    let mut first = true;
    for &(name, used, _) in BLOCKS {
        let properties: Vec<(&str, &[&str])> =
            used.iter().map(|&i| PROPERTIES[usize::from(i)]).collect();
        let air = AIR.contains(&name);
        let always_fluid = FLUIDS.contains(&name);
        let waterlogged = properties.iter().position(|(n, _)| *n == "waterlogged");
        let mut at = vec![0usize; properties.len()];
        let count: usize = properties.iter().map(|(_, values)| values.len()).product();
        for _ in 0..count {
            if !first {
                out.push(b',');
            }
            first = false;
            let fluid =
                always_fluid || waterlogged.is_some_and(|p| properties[p].1[at[p]] == "true");
            out.extend_from_slice(match (air, fluid) {
                (true, true) => b"[true,true]",
                (true, false) => b"[true,false]",
                (false, true) => b"[false,true]",
                (false, false) => b"[false,false]",
            });
            for p in (0..at.len()).rev() {
                at[p] += 1;
                if at[p] < properties[p].1.len() {
                    break;
                }
                at[p] = 0;
            }
        }
    }
    out.push(b']');
    out
}

/// One state: `[id, air, fluid, "Block{id}[k=v,...]", {"properties":{...},"id":id}]`.
fn state_row(
    out: &mut Vec<u8>,
    name: &str,
    air: bool,
    fluid: bool,
    properties: &[(&str, &[&str])],
    at: &[usize],
) {
    let text =
        |out: &mut Vec<u8>, b: bool| out.extend_from_slice(if b { b"true" } else { b"false" });
    out.extend_from_slice(b"[\"");
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"\",");
    text(out, air);
    out.push(b',');
    text(out, fluid);
    out.extend_from_slice(b",\"Block{");
    out.extend_from_slice(name.as_bytes());
    out.push(b'}');
    if !properties.is_empty() {
        out.push(b'[');
        for (p, (key, values)) in properties.iter().enumerate() {
            if p > 0 {
                out.push(b',');
            }
            out.extend_from_slice(key.as_bytes());
            // Gson escapes `=`.
            out.extend_from_slice(br"\u003d");
            out.extend_from_slice(values[at[p]].as_bytes());
        }
        out.push(b']');
    }
    out.extend_from_slice(b"\",{");
    if !properties.is_empty() {
        out.extend_from_slice(br#""properties":{"#);
        for (n, p) in (0..properties.len()).rev().enumerate() {
            if n > 0 {
                out.push(b',');
            }
            out.push(b'"');
            out.extend_from_slice(properties[p].0.as_bytes());
            out.extend_from_slice(b"\":\"");
            out.extend_from_slice(properties[p].1[at[p]].as_bytes());
            out.push(b'"');
        }
        out.extend_from_slice(b"},");
    }
    out.extend_from_slice(b"\"id\":\"");
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b"\"}]");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> String {
        String::from_utf8(facts_json()).unwrap()
    }

    /// The `[...]` row of state `id`, found by counting rows (each starts `["minecraft:`).
    fn row(all: &str, id: usize) -> &str {
        let start = all.match_indices("[\"minecraft:").nth(id).unwrap().0;
        let end = start + all[start..].find("}]").unwrap() + 2;
        &all[start..end]
    }

    fn default_of(all: &str, block: &str) -> usize {
        let key = format!("\"{block}\":");
        let defaults = &all[all.find("\"defaults\":").unwrap()..];
        let at = defaults.find(&key).unwrap() + key.len();
        let end = defaults[at..].find([',', '}']).unwrap();
        defaults[at..at + end].parse().unwrap()
    }

    // Values known from vanilla itself, not from the table: state 0 is air and 1 is stone, a stair
    // has 4 facings x 2 halves x 5 shapes x 2 waterlogged = 80 states and stands north, bottom,
    // straight and dry by default, water has 16 levels and is a fluid, grass is not snowy.
    #[test]
    fn vanilla_states_are_where_vanilla_has_them() {
        let all = text();
        assert!(row(&all, 0).starts_with(r#"["minecraft:air",true,false,"Block{minecraft:air}""#));
        assert!(row(&all, 1).starts_with(r#"["minecraft:stone",false,false,"#));
        assert_eq!(all.matches("[\"minecraft:oak_stairs\",").count(), 80);
        let stairs = row(&all, default_of(&all, "minecraft:oak_stairs"));
        assert!(
            stairs.contains(
                r"facing\u003dnorth,half\u003dbottom,shape\u003dstraight,waterlogged\u003dfalse"
            ),
            "{stairs}"
        );
        assert!(stairs.starts_with(r#"["minecraft:oak_stairs",false,false,"#));
        assert_eq!(all.matches("[\"minecraft:water\",false,true,").count(), 16);
        let grass = row(&all, default_of(&all, "minecraft:grass_block"));
        assert!(grass.contains(r"snowy\u003dfalse"), "{grass}");
    }

    #[test]
    fn waterlogged_states_hold_water_and_dry_ones_do_not() {
        let all = text();
        let wet = all.matches(r#""waterlogged":"true""#).count();
        let dry = all.matches(r#""waterlogged":"false""#).count();
        assert!(
            wet > 0 && wet == dry,
            "every waterloggable block has as many wet as dry states"
        );
        for row in all
            .split("],[")
            .filter(|r| r.contains(r#""waterlogged":"true""#))
            .take(500)
        {
            assert!(
                row.contains(",true,\"Block{") || row.contains(",false,true,"),
                "{row}"
            );
        }
    }

    #[test]
    fn the_output_is_one_json_object_of_the_expected_size() {
        let bytes = facts_json();
        assert_eq!(bytes.len(), table::FACTS_LEN);
        assert!(bytes.starts_with(br#"{"states":[["minecraft:air","#) && bytes.ends_with(b"}}"));
        assert!(
            bytes.len() <= RESERVE,
            "RESERVE is enough for one allocation"
        );
    }

    // Independent of the table's own rules: the flags are the second and third column of every facts row.
    #[test]
    fn block_flags_are_the_facts_air_and_fluid_columns() {
        let facts = text();
        let flags = String::from_utf8(block_flags_json()).unwrap();
        let from_facts: Vec<String> = facts
            .match_indices("[\"minecraft:")
            .map(|(at, _)| {
                let row = &facts[at..];
                let mut columns = row.splitn(4, ',').skip(1);
                format!("[{},{}]", columns.next().unwrap(), columns.next().unwrap())
            })
            .collect();
        assert_eq!(flags, format!("[{}]", from_facts.join(",")));
        assert!(
            flags.starts_with("[[true,false],[false,false]"),
            "air, then stone"
        );
    }

    #[test]
    fn block_flags_match_horizon_prepare_byte_for_byte() {
        let prepared = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/horizon-client/26.4.1")
            .join(FLAGS_FILE);
        let Ok(expected) = std::fs::read(&prepared) else {
            eprintln!("skipped: no prepared {}", prepared.display());
            return;
        };
        assert!(
            block_flags_json() == expected,
            "differs from {}",
            prepared.display()
        );
    }

    /// The real oracle: the file the Java exporter wrote, when this checkout has prepared resources.
    #[test]
    fn matches_the_java_exporter_byte_for_byte() {
        let prepared = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/horizon-client/26.4.1")
            .join(FILE);
        let Ok(expected) = std::fs::read(&prepared) else {
            eprintln!("skipped: no prepared {}", prepared.display());
            return;
        };
        let made = facts_json();
        if made != expected {
            let at = made
                .iter()
                .zip(&expected)
                .position(|(a, b)| a != b)
                .unwrap_or(made.len().min(expected.len()));
            let near = |b: &[u8]| {
                String::from_utf8_lossy(&b[at.saturating_sub(80)..(at + 60).min(b.len())])
                    .into_owned()
            };
            panic!(
                "differs at byte {at}:\n made {}\n java {}",
                near(&made),
                near(&expected)
            );
        }
    }
}
