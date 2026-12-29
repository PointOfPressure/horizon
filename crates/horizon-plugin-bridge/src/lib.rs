//! The plugin bridge: one `Hooks` implementation that hands every hook to a [`Runtime`] running plugins written in
//! another language (in the browser, JavaScript; docs/web-plugin-api.md).
//!
//! The game calls its hooks the way it calls any trait mod's. A hook nobody listens to costs a lookup. For one a
//! plugin listens to, the bridge tells the runtime the event as JSON, from the fields of the event a plugin can use
//! (numbers, text, positions, ids); the runtime runs the plugins' listeners in order and returns the event as they
//! left it; the bridge copies the changes back: a field the event holds by value, `cancelled` as `Flow::Cancel`, and
//! `result` as the answer of a hook that has one.
//!
//! The bridge is generated from the hook catalogue and the hooks' signatures (`horizon-mod-api-gen`, `js_bridge`), so
//! it has every hook, including those added later, and its event fields are the game's own.
#![allow(clippy::all)]
// The generated bridge names every hook's arguments, and most hooks use few of them.
#![allow(unused_variables, unused_mut)]
use mod_api::*;
use serde_json::Value;

/// The id the bridge is installed under: not a package, so a player's mod list never turns it off.
pub const MOD_ID: &str = "web-plugins";

/// What runs the plugins: the other side of the bridge.
pub trait Runtime: Send + Sync {
    /// Whether any plugin listens to the hook (its place in [`HOOKS`]). Asked before anything is built, so it must
    /// be cheap.
    fn listening(&self, hook: usize) -> bool;
    /// Runs the plugins' listeners for the hook with the event, and returns the event as they left it; `None` when
    /// they could not run (the game goes on as if no plugin had listened).
    fn call(&self, hook: usize, name: &str, event: Value) -> Option<Value>;
}

/// The hooks handed to `runtime`; install it as a trait mod (`mod_api::__private::try_install`).
pub struct Bridge<R: Runtime> {
    runtime: R,
}

impl<R: Runtime> Bridge<R> {
    pub fn new(runtime: R) -> Self {
        Self { runtime }
    }
}

/// A value as a plugin sees it.
pub trait ToJson {
    fn to_json(&self) -> Value;
}

/// A value as a plugin may set it: `None` when what it set is not one.
pub trait FromJson: Sized {
    fn from_json(value: &Value) -> Option<Self>;
}

impl<T: ToJson + ?Sized> ToJson for &T {
    fn to_json(&self) -> Value {
        (**self).to_json()
    }
}
impl ToJson for bool {
    fn to_json(&self) -> Value {
        Value::Bool(*self)
    }
}
impl FromJson for bool {
    fn from_json(value: &Value) -> Option<Self> {
        value.as_bool()
    }
}
macro_rules! integers {
    ($($t:ty),*) => {$(
        impl ToJson for $t {
            fn to_json(&self) -> Value {
                Value::from(*self)
            }
        }
        impl FromJson for $t {
            fn from_json(value: &Value) -> Option<Self> {
                // A plugin's number may be a float with nothing after the point (JavaScript has one number type).
                value
                    .as_i64()
                    .and_then(|n| <$t>::try_from(n).ok())
                    .or_else(|| value.as_u64().and_then(|n| <$t>::try_from(n).ok()))
                    .or_else(|| {
                        value
                            .as_f64()
                            .filter(|f| f.fract() == 0.0 && f.is_finite())
                            .and_then(|f| <$t>::try_from(f as i64).ok())
                    })
            }
        }
    )*};
}
integers!(i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);
macro_rules! floats {
    ($($t:ty),*) => {$(
        impl ToJson for $t {
            fn to_json(&self) -> Value {
                // JSON has no NaN or infinity.
                serde_json::Number::from_f64(f64::from(*self)).map_or(Value::Null, Value::Number)
            }
        }
        impl FromJson for $t {
            fn from_json(value: &Value) -> Option<Self> {
                value.as_f64().map(|f| f as $t)
            }
        }
    )*};
}
floats!(f32, f64);
impl ToJson for str {
    fn to_json(&self) -> Value {
        Value::String(self.to_owned())
    }
}
impl ToJson for String {
    fn to_json(&self) -> Value {
        Value::String(self.clone())
    }
}
impl<T: ToJson, const N: usize> ToJson for [T; N] {
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(ToJson::to_json).collect())
    }
}
impl<T: FromJson, const N: usize> FromJson for [T; N] {
    fn from_json(value: &Value) -> Option<Self> {
        let items = value.as_array()?;
        if items.len() != N {
            return None;
        }
        items
            .iter()
            .map(T::from_json)
            .collect::<Option<Vec<T>>>()?
            .try_into()
            .ok()
    }
}
impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self) -> Value {
        self.as_ref().map_or(Value::Null, ToJson::to_json)
    }
}
impl FromJson for (i32, i32) {
    fn from_json(value: &Value) -> Option<Self> {
        let [a, b] = <[i32; 2]>::from_json(value)?;
        Some((a, b))
    }
}
/// A UUID as text, `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
impl ToJson for u128 {
    fn to_json(&self) -> Value {
        let h = format!("{self:032x}");
        Value::String(format!(
            "{}-{}-{}-{}-{}",
            &h[..8],
            &h[8..12],
            &h[12..16],
            &h[16..20],
            &h[20..]
        ))
    }
}
impl ToJson for BlockStateId {
    fn to_json(&self) -> Value {
        Value::from(self.0)
    }
}
impl FromJson for BlockStateId {
    fn from_json(value: &Value) -> Option<Self> {
        u32::from_json(value).map(BlockStateId)
    }
}
/// A block position as `[x, y, z]`.
impl ToJson for BlockPos {
    fn to_json(&self) -> Value {
        [self.x, self.y, self.z].to_json()
    }
}
impl ToJson for LevelDimension {
    fn to_json(&self) -> Value {
        Value::from(match self {
            LevelDimension::Overworld => "minecraft:overworld",
            LevelDimension::Nether => "minecraft:the_nether",
            LevelDimension::End => "minecraft:the_end",
            LevelDimension::Custom(_) => "custom",
        })
    }
}
impl ToJson for Direction {
    fn to_json(&self) -> Value {
        Value::String(format!("{self:?}").to_lowercase())
    }
}
impl ToJson for Hand {
    fn to_json(&self) -> Value {
        Value::from(match self {
            Hand::Main => "main",
            Hand::Off => "off",
        })
    }
}

impl ToJson for mod_api::KeyAction {
    fn to_json(&self) -> Value {
        Value::from(match self {
            mod_api::KeyAction::Release => "release",
            mod_api::KeyAction::Press => "press",
            mod_api::KeyAction::Repeat => "repeat",
        })
    }
}
/// A right click on a block: where, which face, which hand.
impl ToJson for BlockClick<'_> {
    fn to_json(&self) -> Value {
        serde_json::json!({
            "pos": self.pos.to_json(),
            "face": self.hit.face.to_json(),
            "hand": self.hand.to_json(),
        })
    }
}
/// A right click with an item: where the player stood, which hand.
impl ToJson for ItemClick<'_> {
    fn to_json(&self) -> Value {
        serde_json::json!({ "pos": self.pos.to_json(), "hand": self.hand.to_json() })
    }
}

include!(concat!(env!("OUT_DIR"), "/mod_api_js_bridge.rs"));

struct ProbeHost;
impl mod_api::prelude::BlockEntitiesHost for ProbeHost {}
impl mod_api::prelude::BlockStatesHost for ProbeHost {}
impl mod_api::prelude::ClientViewHost for ProbeHost {}
impl mod_api::prelude::ConfigHost for ProbeHost {}
impl mod_api::prelude::DiagnosticsHost for ProbeHost {}
impl mod_api::prelude::EntitiesHost for ProbeHost {}
impl mod_api::prelude::FluidsHost for ProbeHost {}
impl mod_api::prelude::ItemEntitiesHost for ProbeHost {}
impl mod_api::prelude::ItemsHost for ProbeHost {}
impl mod_api::prelude::KeysHost for ProbeHost {}
impl mod_api::prelude::LevelsHost for ProbeHost {}
impl mod_api::prelude::LivingHost for ProbeHost {}
impl mod_api::prelude::MathHost for ProbeHost {}
impl mod_api::prelude::MobsHost for ProbeHost {}
impl mod_api::prelude::ModStateHost for ProbeHost {}
impl mod_api::prelude::PayloadTokensHost for ProbeHost {}
impl mod_api::prelude::PlayersHost for ProbeHost {}
impl mod_api::prelude::RecipePropertiesHost for ProbeHost {}
impl mod_api::prelude::RecipesHost for ProbeHost {}
impl mod_api::prelude::ResourcesHost for ProbeHost {}
impl mod_api::prelude::TagsHost for ProbeHost {}
impl mod_api::prelude::TextHost for ProbeHost {}
impl mod_api::prelude::WorldEditHost for ProbeHost {}
impl Host for ProbeHost {}
impl mod_api::prelude::AdvancementsServerHost for ProbeHost {}
impl mod_api::prelude::BlockEntitiesServerHost for ProbeHost {}
impl mod_api::prelude::BlockStatesServerHost for ProbeHost {}
impl mod_api::prelude::BossBarsServerHost for ProbeHost {}
impl mod_api::prelude::ConfigServerHost for ProbeHost {}
impl mod_api::prelude::DiagnosticsServerHost for ProbeHost {}
impl mod_api::prelude::DisplaysServerHost for ProbeHost {}
impl mod_api::prelude::EntitiesServerHost for ProbeHost {}
impl mod_api::prelude::HttpServerHost for ProbeHost {}
impl mod_api::prelude::ItemsServerHost for ProbeHost {}
impl mod_api::prelude::MenusServerHost for ProbeHost {}
impl mod_api::prelude::MerchantsServerHost for ProbeHost {}
impl mod_api::prelude::MinecartsServerHost for ProbeHost {}
impl mod_api::prelude::MobsServerHost for ProbeHost {}
impl mod_api::prelude::ModEnchantmentsServerHost for ProbeHost {}
impl mod_api::prelude::ModSlotsServerHost for ProbeHost {}
impl mod_api::prelude::ModStateServerHost for ProbeHost {}
impl mod_api::prelude::NetworkServerHost for ProbeHost {}
impl mod_api::prelude::PayloadsServerHost for ProbeHost {}
impl mod_api::prelude::PlayersServerHost for ProbeHost {}
impl mod_api::prelude::ProjectilesServerHost for ProbeHost {}
impl mod_api::prelude::ScoreboardServerHost for ProbeHost {}
impl mod_api::prelude::ServicesServerHost for ProbeHost {}
impl mod_api::prelude::TextServerHost for ProbeHost {}
impl mod_api::prelude::WorldEditServerHost for ProbeHost {}
impl ServerHost for ProbeHost {}
impl mod_api::prelude::AudioClientHost for ProbeHost {}
impl mod_api::prelude::ClientInputClientHost for ProbeHost {}
impl mod_api::prelude::ClientMotionClientHost for ProbeHost {}
impl mod_api::prelude::ClientNarratorClientHost for ProbeHost {}
impl mod_api::prelude::ClientOptionsClientHost for ProbeHost {}
impl mod_api::prelude::ClientRenderClientHost for ProbeHost {}
impl mod_api::prelude::ClientTextClientHost for ProbeHost {}
impl mod_api::prelude::ClientViewClientHost for ProbeHost {}
impl mod_api::prelude::ConfigClientHost for ProbeHost {}
impl mod_api::prelude::DrawClientHost for ProbeHost {}
impl mod_api::prelude::EffectsClientHost for ProbeHost {}
impl mod_api::prelude::ExportClientHost for ProbeHost {}
impl mod_api::prelude::HudLayersClientHost for ProbeHost {}
impl mod_api::prelude::ItemParticlesClientHost for ProbeHost {}
impl mod_api::prelude::ItemsClientHost for ProbeHost {}
impl mod_api::prelude::MenusClientHost for ProbeHost {}
impl mod_api::prelude::MerchantsClientHost for ProbeHost {}
impl mod_api::prelude::NetworkClientHost for ProbeHost {}
impl mod_api::prelude::PayloadsClientHost for ProbeHost {}
impl mod_api::prelude::PlayersClientHost for ProbeHost {}
impl mod_api::prelude::RecipesClientHost for ProbeHost {}
impl mod_api::prelude::RecordingClientHost for ProbeHost {}
impl mod_api::prelude::RecordingsClientHost for ProbeHost {}
impl mod_api::prelude::ReplayClientHost for ProbeHost {}
impl mod_api::prelude::ScoreboardClientHost for ProbeHost {}
impl mod_api::prelude::ScreensClientHost for ProbeHost {}
impl mod_api::prelude::ServicesClientHost for ProbeHost {}
impl mod_api::prelude::TitleRequestClientHost for ProbeHost {}
impl mod_api::prelude::WindowIconClientHost for ProbeHost {}
impl mod_api::prelude::WorldRequestClientHost for ProbeHost {}
impl mod_api::prelude::HttpClientHost for ProbeHost {}
impl mod_api::prelude::ToastsClientHost for ProbeHost {}
impl mod_api::prelude::WebsocketClientHost for ProbeHost {}
impl ClientHost for ProbeHost {}

/// The game's own `compute_fov` dispatch over the installed mods, for checks that have no world.
pub fn probe_fov(degrees: f32) -> f32 {
    let mut degrees = degrees;
    dispatch_compute_fov(&ProbeHost, 0.0, [0.0; 3], &mut degrees);
    degrees
}

/// The game's own `server_chat` dispatch over the installed mods; true when one cancelled the message.
pub fn probe_chat(name: &str, message: &str) -> bool {
    let (mut text, mut replies, mut cancel) = (Text::literal(message), Vec::new(), false);
    dispatch_server_chat(
        &mut ProbeHost,
        mod_api::__private::ServerChatCall {
            player_id: 1,
            player: 1,
            username: name,
            raw_text: message,
            message: &mut text,
            replies: &mut replies,
            cancel: &mut cancel,
        },
    );
    cancel
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::testing::with_dispatch;
    use std::sync::{Arc, Mutex};

    /// Stands in for the plugins: a script answers each call, and every call is written down.
    struct Script {
        listens: Vec<&'static str>,
        calls: Arc<Mutex<Vec<(String, Value)>>>,
        answer: Box<dyn Fn(&str, Value) -> Option<Value> + Send + Sync>,
    }
    impl Runtime for Script {
        fn listening(&self, hook: usize) -> bool {
            self.listens.contains(&HOOKS[hook])
        }
        fn call(&self, _hook: usize, name: &str, event: Value) -> Option<Value> {
            self.calls
                .lock()
                .unwrap()
                .push((name.to_owned(), event.clone()));
            (self.answer)(name, event)
        }
    }
    fn mods(
        listens: Vec<&'static str>,
        answer: impl Fn(&str, Value) -> Option<Value> + Send + Sync + 'static,
    ) -> (Mods, Arc<Mutex<Vec<(String, Value)>>>) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let bridge = Bridge::new(Script {
            listens,
            calls: calls.clone(),
            answer: Box::new(answer),
        });
        let entry = ModEntry::new(MOD_ID, Box::new(bridge));
        (Arc::from(vec![entry]), calls)
    }

    #[test]
    fn almost_every_hook_is_bridged() {
        assert!(HOOKS.len() >= 400, "{} hooks", HOOKS.len());
        for name in [
            "render_frame_pre",
            "client_tick_pre",
            "compute_fov",
            "server_chat",
            "block_changed",
            "gui_layer_draw",
            "input_key",
        ] {
            assert!(HOOKS.contains(&name), "{name}");
        }
        let unique: std::collections::BTreeSet<_> = HOOKS.iter().collect();
        assert_eq!(unique.len(), HOOKS.len(), "a hook appears twice");
    }

    #[test]
    fn a_plugin_can_change_the_field_of_view() {
        let (mods, calls) = mods(vec!["compute_fov"], |_, mut event| {
            let degrees = event["degrees"].as_f64().unwrap();
            event["degrees"] = Value::from(degrees * 0.5);
            Some(event)
        });
        let mut degrees = 70.0f32;
        with_dispatch(mods, || {
            dispatch_compute_fov(&ProbeHost, 0.25, [1.5, 64.0, -2.0], &mut degrees)
        });
        assert_eq!(degrees, 35.0);
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "compute_fov");
        assert_eq!(calls[0].1["camera"], serde_json::json!([1.5, 64.0, -2.0]));
        assert_eq!(calls[0].1["partial"], 0.25);
        assert_eq!(calls[0].1["degrees"], 70.0);
    }

    /// The `server_chat` dispatch for one message; true when it was cancelled.
    fn chat(player: u128, name: &str, message: &str) -> bool {
        let (mut text, mut replies, mut cancel) = (Text::literal(message), Vec::new(), false);
        dispatch_server_chat(
            &mut ProbeHost,
            mod_api::__private::ServerChatCall {
                player_id: 1,
                player,
                username: name,
                raw_text: message,
                message: &mut text,
                replies: &mut replies,
                cancel: &mut cancel,
            },
        );
        cancel
    }

    #[test]
    fn a_plugin_can_cancel_a_chat_message() {
        let (mods, calls) = mods(vec!["server_chat"], |_, event| {
            let mut event = event;
            if event["raw_text"].as_str() == Some("spam") {
                event["cancelled"] = Value::Bool(true);
            }
            Some(event)
        });
        with_dispatch(mods, || {
            assert!(
                !chat(0x1234_5678_9abc_def0_1122_3344_5566_7788, "Steve", "hello"),
                "an ordinary message goes through"
            );
            assert!(chat(7, "Steve", "spam"), "the plugin cancelled it");
        });
        let calls = calls.lock().unwrap();
        assert_eq!(calls[0].1["username"], "Steve");
        assert_eq!(calls[0].1["player"], "12345678-9abc-def0-1122-334455667788");
        assert!(
            calls[0].1.get("replies").is_none(),
            "the game's own list is not told"
        );
    }

    #[test]
    fn a_hook_nobody_listens_to_builds_no_event_and_calls_nothing() {
        let (mods, calls) = mods(vec!["tick"], |_, event| Some(event));
        let mut degrees = 70.0f32;
        with_dispatch(mods, || {
            dispatch_compute_fov(&ProbeHost, 0.0, [0.0; 3], &mut degrees)
        });
        assert_eq!(degrees, 70.0);
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn a_plugin_that_fails_leaves_the_game_as_it_was() {
        let (mods, _) = mods(vec!["compute_fov", "server_chat"], |_, _| None);
        let mut degrees = 70.0f32;
        with_dispatch(mods, || {
            dispatch_compute_fov(&ProbeHost, 0.0, [0.0; 3], &mut degrees);
            assert!(!chat(1, "a", "b"));
        });
        assert_eq!(degrees, 70.0);
    }

    #[test]
    fn a_value_the_plugin_sets_to_the_wrong_kind_is_ignored() {
        let (mods, _) = mods(vec!["compute_fov"], |_, mut event| {
            event["degrees"] = Value::from("wide");
            event["camera"] = serde_json::json!([1.0, 2.0]);
            Some(event)
        });
        let mut degrees = 70.0f32;
        with_dispatch(mods, || {
            dispatch_compute_fov(&ProbeHost, 0.0, [0.0; 3], &mut degrees)
        });
        assert_eq!(degrees, 70.0, "text is not a field of view");
    }

    #[test]
    fn every_hook_has_a_description_a_plugin_can_ask_for() {
        for name in HOOKS {
            let (fields, kind) =
                describe(name).unwrap_or_else(|| panic!("{name} has no description"));
            assert!(
                matches!(kind, "listen" | "cancel" | "answer"),
                "{name}: {kind}"
            );
            for (field, _, _) in fields {
                assert!(!field.is_empty());
            }
        }
        assert!(describe("not_a_hook").is_none());
        let (fields, kind) = describe("compute_fov").unwrap();
        assert_eq!(kind, "listen");
        assert!(fields.contains(&("degrees", "f32", true)));
    }

    #[test]
    fn numbers_a_plugin_sets_come_back_as_the_fields_type() {
        assert_eq!(i32::from_json(&serde_json::json!(5)), Some(5));
        assert_eq!(
            i32::from_json(&serde_json::json!(5.0)),
            Some(5),
            "JavaScript has one number type"
        );
        assert_eq!(i32::from_json(&serde_json::json!(5.5)), None);
        assert_eq!(u8::from_json(&serde_json::json!(300)), None);
        assert_eq!(f32::from_json(&serde_json::json!(2)), Some(2.0));
        assert_eq!(
            <[i32; 3]>::from_json(&serde_json::json!([1, 2, 3])),
            Some([1, 2, 3])
        );
        assert_eq!(<[i32; 3]>::from_json(&serde_json::json!([1, 2])), None);
        assert_eq!(bool::from_json(&serde_json::json!(1)), None);
    }
}
