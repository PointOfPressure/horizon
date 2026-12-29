//! The page's stand-in for [`steam_sdl`](self): SDL does not build for the browser, whose own
//! gamepad API (through gilrs) is the only reader there.
use horizon_client::gamepad::{PadState, Seen};

pub(super) mod rumble {
    use super::super::{Grips, PadId};
    use horizon_client::gamepad::Pulse;

    pub(crate) fn supported(_vendor: Option<u16>, _product: Option<u16>) -> bool {
        false
    }

    #[derive(Default)]
    pub(crate) struct Motor;

    impl Motor {
        pub(in super::super) fn play_mapped(
            &mut self,
            grips: &mut Grips,
            gilrs: &mut gilrs::Gilrs,
            id: PadId,
            pulse: Pulse,
        ) -> bool {
            grips.play(gilrs, id, pulse);
            false
        }
        pub(crate) fn follow(&mut self, _active: Option<gilrs::GamepadId>, _solo: bool) {}
        pub(crate) fn stop(&mut self) {}
        pub(crate) fn play(
            &mut self,
            _source: Option<(&gilrs::Gilrs, gilrs::GamepadId)>,
            _pulse: Pulse,
        ) -> bool {
            false
        }
    }
}

pub(super) fn is_steam_physical(vendor: Option<u16>, product: Option<u16>) -> bool {
    vendor == Some(0x28de) && product != Some(0x11ff)
}
pub(super) fn is_switch_2(vendor: Option<u16>, product: Option<u16>) -> bool {
    vendor == Some(0x057e) && product == Some(0x2069)
}
pub(super) fn pump() {}
pub(super) fn forget(_id: gilrs::GamepadId) {}
pub(super) fn connected(_id: gilrs::GamepadId, _pad: &gilrs::Gamepad) {}
pub(super) fn mapped(_id: gilrs::GamepadId) -> bool {
    false
}
pub(super) fn with_extras(common: PadState, _sdl: PadState) -> PadState {
    common
}
pub(super) fn replay(
    _id: gilrs::GamepadId,
    _seen: &mut Seen,
    _peaks: &mut [[f32; 2]; 2],
    _common: Option<PadState>,
) {
}
pub(super) fn state_for(
    _gilrs: &gilrs::Gilrs,
    _id: gilrs::GamepadId,
    _vendor: Option<u16>,
    _product: Option<u16>,
) -> Option<PadState> {
    None
}
pub(super) fn state_any(
    _seen: &mut Seen,
    _peaks: &mut [[f32; 2]; 2],
) -> Option<(PadState, String, u16, u16)> {
    None
}
