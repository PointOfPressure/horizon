//! Where the HUD's corner boxes sit. Every box a mod (or the minimap) places in a corner goes through
//! `extras_hud::Corners::place`, which stacks them from the corner's edge. A player can nudge each box away from where it
//! would stack, or hide it: the nudges are kept here, in `hud-layout.txt` beside `options.txt`, and Options > Mods > HUD boxes
//! edits them.
//!
//! A box is named by its corner and its place in that corner's stack, counted from the edge (`top_left.0` is the first
//! box placed in the top left corner). Boxes place in the same order every frame, so the name keeps pointing at the same
//! box while the same mods are on and show the same boxes; when a box comes and goes the ones after it shift, which is
//! why the editor shows each box's size.
use crate::extras::Corner;
use horizon_files as fs;
use std::{collections::BTreeMap, path::Path};

pub const FILE: &str = "hud-layout.txt";
/// How far one nudge moves a box, in GUI pixels.
pub const STEP: f32 = 2.0;
/// The farthest a box may be moved from its place, in GUI pixels.
pub const LIMIT: f32 = 400.0;

/// A box the HUD placed in the last frame: its corner, its place in the corner's stack and where it ended up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub corner: Corner,
    pub nth: usize,
    /// `[x, y, w, h]` in GUI pixels, with the player's nudge applied.
    pub rect: [f32; 4],
}

/// What the player did to one box.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tweak {
    pub dx: f32,
    pub dy: f32,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HudLayout {
    tweaks: BTreeMap<(usize, usize), Tweak>,
}

fn index(corner: Corner) -> usize {
    Corner::ALL.iter().position(|c| *c == corner).unwrap_or(0)
}

impl HudLayout {
    pub fn load(dir: &Path) -> Self {
        fs::read_to_string(dir.join(FILE))
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }

    /// `top_left.1: 4,-2` moves a box; `top_left.1: hidden` hides it. Lines that make no sense are skipped.
    pub fn parse(text: &str) -> Self {
        let mut tweaks: BTreeMap<(usize, usize), Tweak> = BTreeMap::new();
        for line in text.lines() {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let Some((corner, nth)) = name.trim().rsplit_once('.') else {
                continue;
            };
            let (Some(corner), Ok(nth)) = (
                Corner::ALL.iter().position(|c| c.name() == corner),
                nth.parse::<usize>(),
            ) else {
                continue;
            };
            let tweak = tweaks.entry((corner, nth)).or_default();
            let value = value.trim();
            if value == "hidden" {
                tweak.hidden = true;
            } else if let Some((dx, dy)) = value.split_once(',')
                && let (Ok(dx), Ok(dy)) = (dx.trim().parse::<f32>(), dy.trim().parse::<f32>())
                && dx.is_finite()
                && dy.is_finite()
            {
                tweak.dx = dx.clamp(-LIMIT, LIMIT);
                tweak.dy = dy.clamp(-LIMIT, LIMIT);
            }
        }
        tweaks.retain(|_, t| *t != Tweak::default());
        Self { tweaks }
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        for ((corner, nth), t) in &self.tweaks {
            let name = Corner::ALL[*corner].name();
            if t.hidden {
                out.push_str(&format!("{name}.{nth}: hidden\n"));
            }
            if t.dx != 0.0 || t.dy != 0.0 {
                out.push_str(&format!("{name}.{nth}: {},{}\n", t.dx, t.dy));
            }
        }
        out
    }

    pub fn save(&self, dir: &Path) {
        let path = dir.join(FILE);
        if self.tweaks.is_empty() && !fs::exists(&path) {
            return;
        }
        let _ = fs::write(path, self.serialize());
    }

    pub fn tweak(&self, corner: Corner, nth: usize) -> Tweak {
        self.tweaks
            .get(&(index(corner), nth))
            .copied()
            .unwrap_or_default()
    }

    /// Moves a box by `dx`, `dy` GUI pixels more, within [`LIMIT`] of its place.
    pub fn nudge(&mut self, corner: Corner, nth: usize, dx: f32, dy: f32) {
        let t = self.tweaks.entry((index(corner), nth)).or_default();
        t.dx = (t.dx + dx).clamp(-LIMIT, LIMIT);
        t.dy = (t.dy + dy).clamp(-LIMIT, LIMIT);
        self.tidy();
    }

    pub fn toggle_hidden(&mut self, corner: Corner, nth: usize) {
        let t = self.tweaks.entry((index(corner), nth)).or_default();
        t.hidden = !t.hidden;
        self.tidy();
    }

    /// Puts a box back where it stacks, and shows it.
    pub fn reset(&mut self, corner: Corner, nth: usize) {
        self.tweaks.remove(&(index(corner), nth));
    }

    pub fn reset_all(&mut self) {
        self.tweaks.clear();
    }

    pub fn is_default(&self) -> bool {
        self.tweaks.is_empty()
    }

    fn tidy(&mut self) {
        self.tweaks.retain(|_, t| *t != Tweak::default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_changed_is_the_default_and_is_not_written() {
        let mut layout = HudLayout::default();
        assert!(layout.is_default());
        assert_eq!(layout.serialize(), "");
        layout.nudge(Corner::TopLeft, 0, 2.0, 0.0);
        layout.nudge(Corner::TopLeft, 0, -2.0, 0.0);
        assert!(layout.is_default(), "a nudge back is no tweak");
    }

    #[test]
    fn a_layout_survives_writing_and_reading() {
        let mut layout = HudLayout::default();
        layout.nudge(Corner::BottomRight, 1, 6.0, -4.0);
        layout.toggle_hidden(Corner::TopLeft, 0);
        let text = layout.serialize();
        assert_eq!(text, "top_left.0: hidden\nbottom_right.1: 6,-4\n");
        assert_eq!(HudLayout::parse(&text), layout);
        assert_eq!(
            layout.tweak(Corner::BottomRight, 1),
            Tweak {
                dx: 6.0,
                dy: -4.0,
                hidden: false
            }
        );
        assert!(layout.tweak(Corner::TopLeft, 0).hidden);
        assert_eq!(layout.tweak(Corner::TopRight, 3), Tweak::default());
    }

    #[test]
    fn nonsense_lines_are_skipped_and_values_are_kept_in_range() {
        let layout = HudLayout::parse(
            "garbage\nmoon.0: 1,1\ntop_left.x: 1,1\ntop_left.0: wide\ntop_left.1: 9999,-9999\ntop_left.2: nan,1\n",
        );
        assert_eq!(
            layout.tweak(Corner::TopLeft, 1),
            Tweak {
                dx: LIMIT,
                dy: -LIMIT,
                hidden: false
            }
        );
        assert_eq!(layout.tweak(Corner::TopLeft, 0), Tweak::default());
        assert_eq!(layout.tweak(Corner::TopLeft, 2), Tweak::default());
        assert_eq!(layout.serialize(), "top_left.1: 400,-400\n");
    }

    #[test]
    fn a_nudge_stops_at_the_limit_and_reset_puts_a_box_back() {
        let mut layout = HudLayout::default();
        for _ in 0..1000 {
            layout.nudge(Corner::TopRight, 0, STEP, 0.0);
        }
        assert_eq!(layout.tweak(Corner::TopRight, 0).dx, LIMIT);
        layout.toggle_hidden(Corner::TopRight, 0);
        layout.reset(Corner::TopRight, 0);
        assert!(layout.is_default());
        layout.nudge(Corner::TopLeft, 0, 2.0, 2.0);
        layout.reset_all();
        assert!(layout.is_default());
    }
}
