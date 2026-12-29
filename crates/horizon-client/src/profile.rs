//! The player's profile in the browser build: the offline name, a skin (one of
//! the game's own default skins, or a picture the player imported) and an
//! imported cape. The launcher page edits them (the game has no screen for
//! it) and hands them over before every Play ([`write_all`]).
//!
//! The name is the offline name's own line in `horizon-player.txt`
//! ([`crate::offline_name`]), so every join uses it; the skin and cape are
//! more lines there, with the pictures in `horizon-skin.png` and
//! `horizon-cape.png`. [`apply`] shows them on the player in the game and
//! sends them with an Eaglercraft server's login.
use horizon_files as fs;
use std::{path::Path, sync::Mutex};

/// The default skins to pick from (DefaultPlayerSkin's characters).
pub const CHARACTERS: [&str; 9] = [
    "steve", "alex", "ari", "efe", "kai", "makena", "noor", "sunny", "zuri",
];
const SKIN_FILE: &str = "horizon-skin.png";
const CAPE_FILE: &str = "horizon-cape.png";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skin {
    /// One of [`CHARACTERS`].
    Default(usize),
    /// `horizon-skin.png`.
    Custom,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub skin: Skin,
    /// Three-pixel arms.
    pub slim: bool,
    /// Wears `horizon-cape.png`.
    pub cape: bool,
}

impl Profile {
    /// A first profile: the generated offline name, Steve.
    pub fn new(dir: &Path) -> Self {
        Self {
            name: crate::offline_name::load_or_create(dir),
            skin: Skin::Default(0),
            slim: false,
            cape: false,
        }
    }

    /// The skin's texture in the game's atlas, for a default one.
    pub fn default_texture(&self) -> Option<String> {
        let Skin::Default(i) = self.skin else {
            return None;
        };
        let model = if self.slim { "slim" } else { "wide" };
        Some(format!(
            "entity/player/{model}/{}",
            CHARACTERS[i % CHARACTERS.len()]
        ))
    }
}

/// The profile saved in `dir`, or `None` before the player made one.
pub fn load(dir: &Path) -> Option<Profile> {
    let text = fs::read_to_string(dir.join(crate::offline_name::FILE)).ok()?;
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.trim_end_matches('\r').strip_prefix(key))
            .map(str::to_owned)
    };
    let skin = value("skin:")?;
    let name = value("name:").filter(|n| crate::offline_name::is_valid(n))?;
    let skin = match skin.as_str() {
        "custom" if fs::exists(dir.join(SKIN_FILE)) => Skin::Custom,
        other => Skin::Default(CHARACTERS.iter().position(|c| *c == other).unwrap_or(0)),
    };
    Some(Profile {
        name,
        skin,
        slim: value("slim:").as_deref() == Some("true"),
        cape: value("cape:").as_deref() == Some("true") && fs::exists(dir.join(CAPE_FILE)),
    })
}

/// Saves the profile in `dir`.
pub fn save(dir: &Path, profile: &Profile) -> std::io::Result<()> {
    let skin = match profile.skin {
        Skin::Default(i) => CHARACTERS[i % CHARACTERS.len()],
        Skin::Custom => "custom",
    };
    fs::write(
        dir.join(crate::offline_name::FILE),
        format!(
            "name:{}\nskin:{skin}\nslim:{}\ncape:{}\n",
            profile.name, profile.slim, profile.cape
        ),
    )
}

/// A skin picture the player imported, checked and kept as the custom skin:
/// 64×64, or the older 64×32.
pub fn import_skin(dir: &Path, png: &[u8]) -> Result<(), String> {
    let (w, h, rgba) = crate::hud::decode_bytes(png).map_err(|e| e.to_string())?;
    crate::skins::process_legacy_skin(w, h, &rgba).ok_or(format!(
        "A skin is 64×64 (or 64×32) pixels; this one is {w}×{h}."
    ))?;
    fs::write(dir.join(SKIN_FILE), png).map_err(|e| e.to_string())
}

/// A cape picture the player imported: 64×32 (or the older 22×17).
pub fn import_cape(dir: &Path, png: &[u8]) -> Result<(), String> {
    let (w, h, rgba) = crate::hud::decode_bytes(png).map_err(|e| e.to_string())?;
    crate::skins::process_cape(w, h, &rgba).ok_or("That picture is not a cape.")?;
    fs::write(dir.join(CAPE_FILE), png).map_err(|e| e.to_string())
}

/// What the name rule says, for the launcher to show next to a refused name.
pub const NAME_RULE: &str =
    "A name is 1 to 16 characters: letters, digits and symbols, no spaces, accents or emoji.";

/// The launcher's profile written into `dir` for the game to wear
/// ([`load`], [`apply`]): `skin` is `"custom"` (with `skin_png`) or one of
/// [`CHARACTERS`]; no `cape_png` means no cape. The pictures are checked as
/// [`import_skin`] and [`import_cape`] check them, and nothing is changed
/// when any part is refused.
pub fn write_all(
    dir: &Path,
    name: &str,
    skin: &str,
    slim: bool,
    skin_png: Option<&[u8]>,
    cape_png: Option<&[u8]>,
) -> Result<(), String> {
    if !crate::offline_name::is_valid(name) {
        return Err(NAME_RULE.into());
    }
    let look = if skin == "custom" {
        Skin::Custom
    } else {
        Skin::Default(
            CHARACTERS
                .iter()
                .position(|c| *c == skin)
                .ok_or(format!("There is no default skin called {skin}."))?,
        )
    };
    // Check both pictures before the first file is written.
    let check_skin = |png: &[u8]| {
        let (w, h, rgba) = crate::hud::decode_bytes(png).map_err(|e| e.to_string())?;
        crate::skins::process_legacy_skin(w, h, &rgba)
            .map(|_| ())
            .ok_or(format!(
                "A skin is 64×64 (or 64×32) pixels; this one is {w}×{h}."
            ))
    };
    match (&look, skin_png) {
        (Skin::Custom, Some(png)) => check_skin(png)?,
        (Skin::Custom, None) => return Err("Choose a skin picture first.".into()),
        _ => {}
    }
    if let Some(png) = cape_png {
        let (w, h, rgba) = crate::hud::decode_bytes(png).map_err(|e| e.to_string())?;
        crate::skins::process_cape(w, h, &rgba).ok_or("That picture is not a cape.")?;
    }
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    match (&look, skin_png) {
        (Skin::Custom, Some(png)) => import_skin(dir, png)?,
        _ => {
            let _ = fs::remove_file(dir.join(SKIN_FILE));
        }
    }
    match cape_png {
        Some(png) => import_cape(dir, png)?,
        None => {
            let _ = fs::remove_file(dir.join(CAPE_FILE));
        }
    }
    save(
        dir,
        &Profile {
            name: name.to_owned(),
            skin: look,
            slim,
            cape: cape_png.is_some(),
        },
    )
    .map_err(|e| e.to_string())
}

/// No profile: the name stays (it is the one joins use), and the skin, arms
/// and cape go back to the game's default. The launcher calls it when the
/// player has not made a profile.
pub fn clear(dir: &Path) {
    let _ = fs::remove_file(dir.join(SKIN_FILE));
    let _ = fs::remove_file(dir.join(CAPE_FILE));
    if let Some(p) = load(dir) {
        let _ = fs::write(
            dir.join(crate::offline_name::FILE),
            format!("name:{}\n", p.name),
        );
    }
}

/// The skin's 64×64 RGBA pixels: the imported picture, or the default
/// skin's texture from the resources.
pub fn skin_pixels(dir: &Path, resources: &Path, profile: &Profile) -> Option<Vec<u8>> {
    let path = match profile.default_texture() {
        Some(texture) => resources.join(format!("assets/minecraft/textures/{texture}.png")),
        None => dir.join(SKIN_FILE),
    };
    let (w, h, rgba) = crate::hud::decode_bytes(&fs::read(path).ok()?).ok()?;
    crate::skins::process_legacy_skin(w, h, &rgba)
}

/// The cape's pixels as the game's skin slots lay it out (64×64, the cape
/// in the top half).
pub fn cape_pixels(dir: &Path) -> Option<Vec<u8>> {
    let (w, h, rgba) = crate::hud::decode_bytes(&fs::read(dir.join(CAPE_FILE)).ok()?).ok()?;
    crate::skins::process_cape(w, h, &rgba)
}

/// Shows the profile's skin and cape on the player and sends them with
/// Eaglercraft logins from now on.
pub fn apply(dir: &Path, resources: &Path, profile: &Profile) {
    let skin = skin_pixels(dir, resources, profile);
    let cape = profile.cape.then(|| cape_pixels(dir)).flatten();
    set_login_look(
        skin.as_deref().map(|s| (s.to_vec(), profile.slim)),
        cape.as_deref().map(|c| c[..64 * 32 * 4].to_vec()),
    );
    let own = match (profile.default_texture(), skin) {
        (Some(texture), _) => crate::skins::OwnSkin::Default(texture),
        (None, Some(rgba)) => crate::skins::OwnSkin::Custom(rgba),
        (None, None) => crate::skins::OwnSkin::Default("entity/player/wide/steve".into()),
    };
    crate::skins::set_own_look(own, profile.slim, cape);
}

/// The skin (64×64 RGBA, slim arms or not) and cape (64×32 RGBA) an
/// Eaglercraft server's login carries.
pub type LoginLook = (Option<(Vec<u8>, bool)>, Option<Vec<u8>>);

static LOGIN_LOOK: Mutex<LoginLook> = Mutex::new((None, None));

fn set_login_look(skin: Option<(Vec<u8>, bool)>, cape: Option<Vec<u8>>) {
    *LOGIN_LOOK.lock().unwrap_or_else(|e| e.into_inner()) = (skin, cape);
}

/// What the logins to Eaglercraft servers carry from now on.
pub fn login_look() -> LoginLook {
    LOGIN_LOOK.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// How the page learns what the players of an Eaglercraft server wear: asked
/// of the plugin the first time, `None` until it answers.
pub type OtherLooks = fn(u128) -> Option<std::sync::Arc<horizon_protocol::eagler::OtherLook>>;

static OTHER_LOOKS: std::sync::OnceLock<OtherLooks> = std::sync::OnceLock::new();

/// The page registers where Eaglercraft players' looks come from.
pub fn set_other_looks(provider: OtherLooks) {
    let _ = OTHER_LOOKS.set(provider);
}

/// What an Eaglercraft player wears, if the page can tell; `None` on native.
pub fn other_look(uuid: u128) -> Option<std::sync::Arc<horizon_protocol::eagler::OtherLook>> {
    OTHER_LOOKS.get().and_then(|provider| provider(uuid))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_round_trip_and_a_bare_name_is_no_profile() {
        let dir = horizon_files::temp_dir().join(format!("horizon-profile-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        // The offline name alone (what native keeps) is not a profile yet.
        let first = Profile::new(&dir);
        assert_eq!(load(&dir), None);
        let profile = Profile {
            skin: Skin::Default(2),
            slim: true,
            ..first
        };
        save(&dir, &profile).unwrap();
        assert_eq!(load(&dir), Some(profile.clone()));
        assert_eq!(
            profile.default_texture().as_deref(),
            Some("entity/player/slim/ari")
        );
        assert_eq!(
            crate::offline_name::load_or_create(&dir),
            profile.name,
            "the offline name reads the profile's"
        );
        // A custom skin whose picture is gone falls back to Steve.
        save(
            &dir,
            &Profile {
                skin: Skin::Custom,
                ..profile
            },
        )
        .unwrap();
        assert_eq!(load(&dir).unwrap().skin, Skin::Default(0));
        let _ = fs::remove_dir_all(&dir);
    }

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&vec![200u8; (w * h * 4) as usize])
            .unwrap();
        out
    }

    #[test]
    fn the_launchers_profile_is_written_and_worn() {
        let dir =
            horizon_files::temp_dir().join(format!("horizon-profile-all-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (skin, cape) = (png(64, 32), png(64, 32));
        write_all(&dir, "Alex_2", "custom", true, Some(&skin), Some(&cape)).unwrap();
        let p = load(&dir).unwrap();
        assert_eq!(
            (p.name.as_str(), p.skin.clone(), p.slim, p.cape),
            ("Alex_2", Skin::Custom, true, true)
        );
        // Worn: the skin's pixels are the picture's, laid out 64×64.
        let pixels = skin_pixels(&dir, &dir, &p).unwrap();
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert_eq!(pixels[0..3], [200; 3]);
        apply(&dir, &dir, &p);
        assert!(login_look().0.is_some_and(|(_, slim)| slim));
        // A default skin without a cape drops the pictures.
        write_all(&dir, "Alex_2", "ari", false, None, None).unwrap();
        let p = load(&dir).unwrap();
        assert_eq!((p.skin, p.cape), (Skin::Default(2), false));
        assert!(!fs::exists(dir.join(SKIN_FILE)) && !fs::exists(dir.join(CAPE_FILE)));
        // Clearing keeps the name and nothing else.
        clear(&dir);
        assert_eq!(load(&dir), None);
        assert_eq!(crate::offline_name::load_or_create(&dir), "Alex_2");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_launchers_profile_is_refused_whole() {
        let dir =
            horizon_files::temp_dir().join(format!("horizon-profile-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bad = write_all(&dir, "Steve", "custom", false, Some(&png(63, 64)), None).unwrap_err();
        assert!(bad.contains("63×64"), "{bad}");
        assert!(write_all(&dir, "Two Words", "steve", false, None, None).is_err());
        assert!(write_all(&dir, "", "steve", false, None, None).is_err());
        assert!(write_all(&dir, "SeventeenCharsLong", "steve", false, None, None).is_err());
        assert!(write_all(&dir, "Zoë", "steve", false, None, None).is_err());
        assert!(write_all(&dir, "Steve", "custom", false, None, None).is_err());
        assert!(write_all(&dir, "Steve", "nobody", false, None, None).is_err());
        // A good skin with a bad cape writes nothing.
        assert!(
            write_all(
                &dir,
                "Steve",
                "custom",
                false,
                Some(&png(64, 64)),
                Some(b"nope")
            )
            .is_err()
        );
        assert!(!fs::exists(dir.join(SKIN_FILE)) && load(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
