//! Moved here from the game so mods can name it.
#[allow(unused_imports)]
use crate::*;
/// The gap between an overlay and the screen edge or the next overlay.
const MARGIN: f32 = 2.0;
/// Where the next overlay goes in each corner.
// exhaustive: its fields are private, so mods cannot build or destructure it
#[derive(horizon_mod_api_macros::Wire)]
#[wire(internal_field_layouts)]
pub struct Corners {
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Distance from the corner's top or bottom edge, per `Corner::ALL`.
    pub(crate) used: [f32; 4],
    /// How many boxes each corner has had placed, per `Corner::ALL`.
    pub(crate) count: [u32; 4],
    /// The player's `[dx, dy, hidden]` per box (Options > Mods > HUD boxes), keyed `nth * 4 + corner`.
    pub(crate) tweaks: Vec<(u32, [f32; 3])>,
    /// Every box placed, as `(key, [x, y, w, h])`, for the options page.
    pub(crate) placed: Vec<(u32, [f32; 4])>,
}
impl Corners {
    /// `top_right` reserves the status effect icons' rows.
    pub fn new(width: f32, height: f32, top_right: f32) -> Self {
        Self {
            width,
            height,
            used: [0.0, top_right, 0.0, 0.0],
            count: [0; 4],
            tweaks: Vec::new(),
            placed: Vec::new(),
        }
    }
    /// The top-left position of a `w` x `h` box in `corner`, below (or
    /// above) what the corner already holds, moved by the player's nudge.
    /// A box the player hid goes far off screen and takes no room.
    pub fn place(&mut self, corner: Corner, w: f32, h: f32) -> (f32, f32) {
        let i = Corner::ALL.iter().position(|c| *c == corner).unwrap_or(0);
        let key = self.count[i] * 4 + i as u32;
        self.count[i] += 1;
        let [dx, dy, hidden] = self
            .tweaks
            .iter()
            .find(|(k, _)| *k == key)
            .map_or([0.0; 3], |(_, t)| *t);
        let edge = self.used[i] + MARGIN;
        let x = if corner.left() {
            MARGIN
        } else {
            self.width - MARGIN - w
        };
        let y = if corner.top() {
            edge
        } else {
            self.height - edge - h
        };
        if hidden != 0.0 {
            self.placed.push((key, [x, y, w, h]));
            return (-10_000.0, -10_000.0);
        }
        self.used[i] = edge + h;
        let (x, y) = (x + dx, y + dy);
        self.placed.push((key, [x, y, w, h]));
        (x, y)
    }
    /// The player's layout, applied to every box placed from now on.
    // hidden: the game's own, not part of the mod surface
    #[doc(hidden)]
    pub fn set_tweaks(&mut self, tweaks: Vec<(u32, [f32; 3])>) {
        self.tweaks = tweaks;
    }
    /// The boxes placed so far, in the order they were placed.
    // hidden: the game's own, not part of the mod surface
    #[doc(hidden)]
    pub fn take_placed_boxes(&mut self) -> Vec<(u32, [f32; 4])> {
        std::mem::take(&mut self.placed)
    }
}
