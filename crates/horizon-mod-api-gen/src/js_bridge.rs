//! Generate the plugin bridge from the generated mod API.
//!
//! The mod API (`mod_api_generated.rs`) is a `Hooks` trait with one method per catalogued hook, and an event
//! struct for each (`BlockChangedEvent`, ...). A *plugin bridge* is one more `impl Hooks` that, instead of doing
//! anything itself, hands each hook to a runtime that runs plugins written in another language (JavaScript, in
//! the browser). This reads the generated source and writes that impl:
//!
//! * a hook nobody listens to returns before it builds an event;
//! * the event is told to the runtime as JSON, from the fields whose types a plugin can use (numbers, text,
//!   positions, ids); the fields it cannot yet use (the game's own objects) are left out;
//! * what the runtime changes comes back: a field the runtime sets that the event holds by value (`degrees`,
//!   `amount`) is written into the event, `cancelled` becomes `Flow::Cancel`, and a hook that answers with an
//!   `Option` of a plain value takes `result`.
//!
//! The runtime is a trait the caller supplies (`Runtime`, defined by the crate that includes the output), so the
//! output can be tested without a browser.
use quote::ToTokens;
use std::collections::BTreeMap;
use syn::{FnArg, Item, ReturnType, TraitItem, Type};

/// How a field of an event reaches a plugin and comes back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plain {
    /// Told to the plugin and not changeable: a borrowed value, or one the plugin has no business writing.
    Read,
    /// Told to the plugin, and written back when the plugin sets it: a field held by value.
    ReadWrite,
}

/// Whether a plugin can see a field of this type, and whether it can change it.
///
/// `ty` is the type as written in the event struct, with its tokens joined by single spaces removed (`& 'a str`
/// is `&'astr`).
pub fn plain(ty: &str) -> Option<Plain> {
    let ty = ty.replace(' ', "");
    let t = ty.as_str();
    let scalar = |t: &str| {
        matches!(
            t,
            "bool"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "usize"
                | "isize"
                | "f32"
                | "f64"
        )
    };
    let array = |t: &str| {
        t.strip_prefix('[')
            .and_then(|t| t.split_once(';'))
            .is_some_and(|(item, len)| {
                scalar(item) && len.trim_end_matches(']').parse::<usize>().is_ok()
            })
    };
    if scalar(t) || array(t) {
        return Some(Plain::ReadWrite);
    }
    if let Some(inner) = t.strip_prefix("Option<").and_then(|t| t.strip_suffix('>')) {
        return plain(inner).map(|_| Plain::Read);
    }
    if matches!(t, "&'astr" | "String" | "&str") {
        return Some(Plain::Read);
    }
    // Ids and the small value types the game defines.
    if matches!(
        t,
        "u128"
            | "BlockStateId"
            | "BlockPos"
            | "LevelDimension"
            | "Direction"
            | "Hand"
            | "horizon_client::first_person::Hand"
            | "mod_api::KeyAction"
            | "&'aBlockClick<'a>"
            | "&'aItemClick<'a>"
    ) {
        return Some(Plain::Read);
    }
    None
}

/// An answer a plugin can give that is not a field: a block state id, or a pair of numbers.
fn answerable(ty: &str) -> bool {
    matches!(ty.replace(' ', "").as_str(), "BlockStateId" | "(i32,i32)")
}

/// One hook of the trait.
#[derive(Debug)]
pub struct Hook {
    /// The method's name, which is the catalogue's name too.
    pub name: String,
    /// The method's signature as written, from `fn` to the end of its return type.
    pub signature: String,
    /// The name of its event struct, when it takes one.
    pub event: Option<String>,
    /// What the method calls that parameter: `event`, or `event_` where the event has a field of that name.
    pub event_param: String,
    /// What the method answers: nothing, `Flow`, or `Option<T>`.
    pub returns: Returns,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Returns {
    Nothing,
    Flow,
    /// `Option<T>` of a plain scalar, answered by the plugin setting `result`.
    Answer(String),
    /// Anything else: the hook is left at its default.
    Other,
}

/// A field of an event struct: its name and type as written.
#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub ty: String,
}

fn type_text(ty: &Type) -> String {
    ty.to_token_stream().to_string().replace(' ', "")
}

/// The hooks and the events of a generated mod API source.
pub fn read(source: &str) -> Result<(Vec<Hook>, BTreeMap<String, Vec<Field>>), String> {
    let file = syn::parse_file(source).map_err(|e| format!("the generated mod API: {e}"))?;
    let mut hooks = Vec::new();
    let mut events = BTreeMap::new();
    for item in file.items {
        match item {
            Item::Trait(t) if t.ident == "Hooks" => {
                for member in t.items {
                    let TraitItem::Fn(f) = member else { continue };
                    let name = f.sig.ident.to_string();
                    // `register` and the subscription list are the mod's own, not moments of the game.
                    if matches!(
                        name.as_str(),
                        "render" | "register" | "subscribed" | "listeners"
                    ) {
                        continue;
                    }
                    let (event, event_param) = f
                        .sig
                        .inputs
                        .iter()
                        .find_map(|arg| match arg {
                            FnArg::Typed(p) => match &*p.ty {
                                Type::Reference(r) => match &*r.elem {
                                    Type::Path(path) => path
                                        .path
                                        .segments
                                        .last()
                                        .filter(|s| s.ident.to_string().ends_with("Event"))
                                        .map(|s| {
                                            let param = match &*p.pat {
                                                syn::Pat::Ident(i) => i.ident.to_string(),
                                                _ => "event".to_owned(),
                                            };
                                            (Some(s.ident.to_string()), param)
                                        }),
                                    _ => None,
                                },
                                _ => None,
                            },
                            _ => None,
                        })
                        .unwrap_or((None, "event".to_owned()));
                    let returns = match &f.sig.output {
                        ReturnType::Default => Returns::Nothing,
                        ReturnType::Type(_, ty) => {
                            let text = type_text(ty);
                            if text == "Flow" {
                                Returns::Flow
                            } else if let Some(inner) = text
                                .strip_prefix("Option<")
                                .and_then(|t| t.strip_suffix('>'))
                            {
                                if plain(inner) == Some(Plain::ReadWrite) || answerable(inner) {
                                    Returns::Answer(inner.to_owned())
                                } else {
                                    Returns::Other
                                }
                            } else {
                                Returns::Other
                            }
                        }
                    };
                    let mut sig = f.sig.clone();
                    // The generated trait gives every method a default body; the impl needs only the signature.
                    sig.generics.params.clear();
                    hooks.push(Hook {
                        name,
                        signature: sig.to_token_stream().to_string(),
                        event,
                        event_param,
                        returns,
                    });
                }
            }
            Item::Struct(s) if s.ident.to_string().ends_with("Event") => {
                let fields = s
                    .fields
                    .iter()
                    .filter_map(|f| {
                        f.ident.as_ref().map(|name| Field {
                            name: name.to_string(),
                            ty: type_text(&f.ty),
                        })
                    })
                    .collect();
                events.insert(s.ident.to_string(), fields);
            }
            _ => {}
        }
    }
    Ok((hooks, events))
}

/// The Rust that is the bridge: the hook names and an `impl Hooks` for `Bridge<R: Runtime>`.
pub fn generate(source: &str) -> Result<String, String> {
    let (hooks, events) = read(source)?;
    let mut out = String::new();
    out.push_str("// Generated by horizon-mod-api-gen (js_bridge.rs); do not edit by hand.\n");
    out.push_str("/// Every hook the bridge can hand to a plugin, in a fixed order: a hook's place here is its id.\n");
    out.push_str("pub const HOOKS: &[&str] = &[\n");
    let bridged: Vec<&Hook> = hooks
        .iter()
        .filter(|h| h.returns != Returns::Other)
        .collect();
    for h in &bridged {
        out.push_str(&format!("    \"{}\",\n", h.name));
    }
    out.push_str("];\n\n");
    out.push_str("/// What a plugin can know of a hook: its fields (`name`, type, whether it can be changed) and what it answers.\n");
    out.push_str("pub fn describe(hook: &str) -> Option<(&'static [(&'static str, &'static str, bool)], &'static str)> {\n    Some(match hook {\n");
    for h in &bridged {
        let fields = h
            .event
            .as_ref()
            .and_then(|e| events.get(e))
            .map(|fields| {
                fields
                    .iter()
                    .filter_map(|f| {
                        plain(&f.ty).map(|p| {
                            format!("(\"{}\", \"{}\", {})", f.name, f.ty, p == Plain::ReadWrite)
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let answer = match &h.returns {
            Returns::Nothing => "listen",
            Returns::Flow => "cancel",
            Returns::Answer(_) => "answer",
            Returns::Other => unreachable!(),
        };
        out.push_str(&format!(
            "        \"{}\" => (&[{}], \"{}\"),\n",
            h.name,
            fields.join(", "),
            answer
        ));
    }
    out.push_str("        _ => return None,\n    })\n}\n\n");
    out.push_str("impl<R: Runtime + 'static> Hooks for Bridge<R> {\n");
    // A trait mod is only told of the hooks it subscribes to; the generated trait requires the list.
    if source.contains("fn subscribed") {
        out.push_str("    fn subscribed(&self) -> &'static [Option<HookId>] {\n        &[\n");
        for h in &bridged {
            out.push_str(&format!("            hook_ids::{},\n", h.name));
        }
        out.push_str("        ]\n    }\n");
    }
    for (id, h) in bridged.iter().enumerate() {
        out.push_str(&method(id, h, h.event.as_ref().and_then(|e| events.get(e))));
    }
    out.push_str("}\n");
    Ok(out)
}

/// The body of one hook.
fn method(id: usize, hook: &Hook, fields: Option<&Vec<Field>>) -> String {
    let event = hook.event.as_deref().map(|_| "event");
    let mut tell = String::new();
    let mut write_back = String::new();
    for f in fields.into_iter().flatten() {
        let Some(kind) = plain(&f.ty) else { continue };
        tell.push_str(&format!(
            "        tell.insert(\"{0}\".into(), {1}.{0}.to_json());\n",
            f.name, hook.event_param
        ));
        if kind == Plain::ReadWrite {
            write_back.push_str(&format!(
                "        if let Some(v) = told.get(\"{0}\").and_then(|v| FromJson::from_json(v)) {{ {1}.{0} = v; }}\n",
                f.name, hook.event_param
            ));
        }
    }
    let (ret_decl, ret_value, ret_skip) = match &hook.returns {
        Returns::Nothing => ("", String::new(), "return".to_owned()),
        Returns::Flow => (
            "",
            "        if told.get(\"cancelled\").and_then(|v| v.as_bool()) == Some(true) { Flow::Cancel } else { Flow::Continue }\n".to_owned(),
            "return Flow::Continue".to_owned(),
        ),
        Returns::Answer(_) => (
            "",
            "        told.get(\"result\").and_then(|v| FromJson::from_json(v))\n".to_owned(),
            "return None".to_owned(),
        ),
        Returns::Other => unreachable!(),
    };
    let _ = ret_decl;
    let unused = if event.is_some() {
        ""
    } else {
        "        let _ = (&tell, &told);\n"
    };
    format!(
        "    {signature} {{\n        if !self.runtime.listening({id}) {{ {skip}; }}\n        let mut tell = serde_json::Map::new();\n{tell}        let Some(told) = self.runtime.call({id}, \"{name}\", serde_json::Value::Object(tell)) else {{ {skip}; }};\n{write_back}{unused}{ret}    }}\n",
        signature = hook.signature,
        id = id,
        name = hook.name,
        skip = ret_skip,
        tell = tell,
        write_back = write_back,
        unused = unused,
        ret = ret_value,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
        pub trait Hooks: Send + Sync {
            fn render(&self) -> Option<&dyn RenderHooks> { None }
            /// Once a tick.
            fn tick(&self, host: &mut dyn Host, event: &mut TickEvent) { let _ = host; let _ = event; }
            fn player_chat(&self, event: &mut PlayerChatEvent<'_>) -> Flow { let _ = event; Flow::Continue }
            fn compute_fov(&self, host: &dyn Host, event: &mut ComputeFovEvent) { let _ = host; let _ = event; }
            fn use_item(&self, host: &mut dyn Host, event: &mut UseItemEvent<'_>) -> Option<bool> { None }
            fn mob_submit(&self, host: &dyn Host, event: &mut MobSubmitEvent<'_>) -> Flow { Flow::Continue }
            fn weird(&self) -> Vec<String> { Vec::new() }
            fn receive(&self, host: &mut dyn Host, event_: &mut ReceiveEvent<'_>) { let _ = host; }
            fn shape(&self, host: &dyn Host, event: &mut ShapeEvent) -> Option<BlockStateId> { None }
        }
        #[non_exhaustive]
        pub struct ShapeEvent { pub pos: BlockPos }
        #[non_exhaustive]
        pub struct ReceiveEvent<'a> { pub event: &'a str, pub count: i32 }
        #[non_exhaustive]
        pub struct TickEvent { pub tick: u64, pub window: bool }
        #[non_exhaustive]
        pub struct PlayerChatEvent<'a> { pub player: u128, pub name: &'a str, pub message: &'a str, pub replies: &'a mut Vec<Text> }
        #[non_exhaustive]
        pub struct ComputeFovEvent { pub partial: f32, pub camera: [f64; 3], pub degrees: f32 }
        #[non_exhaustive]
        pub struct UseItemEvent<'a> { pub item: &'a ItemStack, pub count: i32, pub at: Option<[i32; 3]> }
        #[non_exhaustive]
        pub struct MobSubmitEvent<'a> { pub mob: &'a NativeMobRender<'a>, pub draw: &'a mut BlockEntityDraw }
    "#;

    #[test]
    fn plain_fields_are_the_values_a_plugin_can_use() {
        for ty in [
            "bool",
            "i32",
            "u64",
            "f32",
            "[f64;3]",
            "[i32;2]",
            "&'astr",
            "u128",
            "BlockPos",
            "mod_api :: KeyAction",
            "& 'a BlockClick < 'a >",
            "Option<[i32;3]>",
            "Option<u128>",
        ] {
            assert!(plain(ty).is_some(), "{ty} should be plain");
        }
        for ty in [
            "&'aItemStack",
            "&'amutVec<Text>",
            "&'amutHudBatch",
            "&'aNativeMobRender<'a>",
            "Vec<String>",
        ] {
            assert_eq!(plain(ty), None, "{ty} is the game's own");
        }
    }

    #[test]
    fn only_a_field_held_by_value_can_be_changed() {
        assert_eq!(plain("f32"), Some(Plain::ReadWrite));
        assert_eq!(plain("[f64;3]"), Some(Plain::ReadWrite));
        assert_eq!(plain("&'astr"), Some(Plain::Read));
        assert_eq!(plain("u128"), Some(Plain::Read));
        assert_eq!(plain("Option<[i32;3]>"), Some(Plain::Read));
    }

    #[test]
    fn the_hooks_and_their_answers_are_read_from_the_trait() {
        let (hooks, events) = read(SOURCE).unwrap();
        let by: BTreeMap<_, _> = hooks.iter().map(|h| (h.name.as_str(), h)).collect();
        assert!(
            !by.contains_key("render"),
            "the render accessor is not a hook"
        );
        assert_eq!(by["tick"].returns, Returns::Nothing);
        assert_eq!(by["player_chat"].returns, Returns::Flow);
        assert_eq!(by["use_item"].returns, Returns::Answer("bool".into()));
        assert_eq!(by["weird"].returns, Returns::Other);
        assert_eq!(by["shape"].returns, Returns::Answer("BlockStateId".into()));
        assert_eq!(by["tick"].event.as_deref(), Some("TickEvent"));
        assert_eq!(events["ComputeFovEvent"].len(), 3);
    }

    #[test]
    fn the_bridge_lists_the_hooks_it_can_hand_over_and_leaves_the_rest() {
        let out = generate(SOURCE).unwrap();
        assert!(out.contains("pub const HOOKS: &[&str] = &["));
        for name in [
            "tick",
            "player_chat",
            "compute_fov",
            "use_item",
            "mob_submit",
        ] {
            assert!(out.contains(&format!("\"{name}\",")), "{name}");
        }
        assert!(
            !out.contains("\"weird\""),
            "a hook with an answer the bridge cannot give is not bridged"
        );
        assert!(!out.contains("\"render\""));
    }

    #[test]
    fn a_hook_is_told_its_plain_fields_and_gets_back_the_ones_held_by_value() {
        let out = generate(SOURCE).unwrap();
        let fov = out
            .split("fn compute_fov")
            .nth(1)
            .unwrap()
            .split("fn ")
            .next()
            .unwrap();
        assert!(fov.contains("tell.insert(\"partial\".into(), event.partial.to_json())"));
        assert!(fov.contains("tell.insert(\"degrees\".into(), event.degrees.to_json())"));
        assert!(fov.contains("event.degrees = v"), "degrees is written back");
        assert!(
            fov.contains("event.camera = v"),
            "an array held by value is written back"
        );
        let chat = out
            .split("fn player_chat")
            .nth(1)
            .unwrap()
            .split("fn ")
            .next()
            .unwrap();
        assert!(chat.contains("tell.insert(\"name\".into(), event.name.to_json())"));
        assert!(!chat.contains("replies"), "the game's own list is left out");
        assert!(
            !chat.contains("event.name = v"),
            "a borrowed field is not written back"
        );
        assert!(chat.contains("\"cancelled\""), "a cancel hook answers Flow");
    }

    #[test]
    fn an_event_that_has_a_field_named_event_is_reached_by_the_parameter_s_own_name() {
        let out = generate(SOURCE).unwrap();
        let receive = out
            .split("fn receive")
            .nth(1)
            .unwrap()
            .split("fn ")
            .next()
            .unwrap();
        assert!(receive.contains("tell.insert(\"event\".into(), event_.event.to_json())"));
        assert!(receive.contains("event_.count = v"));
        assert!(
            !receive.contains(" event.count"),
            "the unsuffixed name is not in scope there"
        );
    }

    #[test]
    fn a_hook_nobody_listens_to_returns_before_it_builds_an_event() {
        let out = generate(SOURCE).unwrap();
        let tick = out
            .split("fn tick")
            .nth(1)
            .unwrap()
            .split("fn ")
            .next()
            .unwrap();
        let listening = tick.find("self.runtime.listening(").unwrap();
        let building = tick.find("serde_json::Map::new()").unwrap();
        assert!(listening < building);
    }

    #[test]
    fn the_description_says_what_a_plugin_can_do_with_each_hook() {
        let out = generate(SOURCE).unwrap();
        assert!(out.contains("\"compute_fov\" => (&[(\"partial\", \"f32\", true), (\"camera\", \"[f64;3]\", true), (\"degrees\", \"f32\", true)], \"listen\")"));
        assert!(out.contains("\"player_chat\" =>"));
        assert!(out.contains("\"cancel\")"));
        assert!(out.contains("\"answer\")"));
    }
}
